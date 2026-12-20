# Noah

A desktop app for running services on your own VPS. There is no agent on the
server: Noah connects over SSH, writes the files a deployment needs, and reads
the host back as the source of truth.

Tauri 2 shell, Svelte 5 UI, Rust core.

## What works today

- **Servers** — add and remove, key or ssh-agent auth, host key pinned before the
  first connect, live probe (OS, Docker, free ports, disk, memory). The status dot
  re-probes on launch and on *Reconnect*. The Community edition leaves host
  setup to you ([Host setup](#host-setup-community-edition)); the official
  build adds one-click bootstrap of Docker Engine, Compose and noah-engine
  (see [Editions](#editions)).
- **Services** — compose stacks only. Paste a `compose.yml`, Noah validates the
  name and writes it to the server, then reconciles the stack with
  `docker compose up -d --remove-orphans`; the Deploy button re-runs exactly
  that, so a save never needs a deploy after it. Services and their containers
  are read back from `/opt/noah` and the
  `com.docker.compose.project.working_dir` Docker label, so the list survives
  restarts without a local database table.
- **Domains** — one shared Traefik gateway per server, installed from the Domains
  tab with the email Let's Encrypt should use. Adding a hostname writes a
  `compose.override.yml` with the routing labels, restarts that stack, and leaves
  your `compose.yml` untouched. Certificates are requested over HTTP-01, so the
  name has to resolve to the server before one is issued; DNS verification asks
  the server what the name resolves to. A hostname can also be disabled: the row,
  its port and its certificate stay, but no labels are written, so the gateway
  stops answering for it and its compose service is free to leave the file.
- The override puts *every* service in the stack on the `noah` network, not just
  the routed one: a service that lists only `noah` drops its compose default
  network, so the rest of the stack would stop resolving it by name. Services
  with their own networks keep them (compose appends list values). Disabled
  hostnames are in the list but write nothing. The override is rewritten from the
  live stack on every domains save, and a compose save prunes entries for
  services that just left the file, so it can never point at a service that is
  gone.
- **Templates** — one entry so far, `lazypock`: Postgres, a pgdog transaction
  pooler and the app, plus the `.env` and config files they mount. See below.
- **Env files** — the Environment tab writes the stack's `.env` with mode 600
  before a single byte lands (compose files and their `.bak` too, since secrets
  get inlined there), removes an emptied file, and applies the stack so compose
  picks the values up. Values are read back from the host, never from SQLite.
- **Volumes and deployments** — deployments are the real `docker compose up`
  output, kept in the app's SQLite. Volumes are read from the Docker API for the
  list and their size; snapshots do not exist.
- Delete runs `docker compose down` first, so containers stop before the
  directory goes; volumes and images are opt-in checkboxes, and the gateway
  itself is refused. The Containers tab can also remove one compose
  service's containers (every replica) on their own, with the same checkboxes;
  that leaves the compose file untouched, so the next `up` brings them back.
  Both refuse while a hostname still routes to that service — disable the
  hostname first, or the stack would keep answering for a name with nothing
  behind it. Each compose save keeps the outgoing file as `compose.yml.bak` and
  refuses a stack that would strand an enabled hostname.
- **Runtime card** — restart policy, healthcheck path and containers per compose
  service, written into the stack's own `compose.yml` (see below).
- **Resources card** — the Advanced tab edits CPU, memory and disk size limits
  per container in the stack (including a template's `db` and `db-pool`), writes
  them into `compose.yml` and re-applies it. Disk size uses Docker's
  `storage_opt.size` on the writable layer and needs a storage driver with quota
  support (e.g. XFS pquota); named volumes are not capped. When the stack has a
  pgdog pool, its `pgdog.toml` is shown and editable there, and both pgdog
  config files are shown on the General tab.
- **Database card** — for a database service, the Advanced tab edits how far it
  is reachable (internal, loopback tunnel, or the port published to the
  addresses typed in — the published case also runs `sudo -n ufw allow from
  <address> to any port <port> proto tcp`, so it needs passwordless sudo and a
  host that has ufw), then rewrites the stack's marker and `compose.yml` and
  applies them. The image is shown, not edited: a new major version is a dump
  and restore, not a setting.
- **Images** — a card on the server page lists every image on the host with its
  size and whether a container still runs from it. A row can be pulled (the
  running container keeps its image until the stack is deployed again) or
  deleted, alone or in bulk. An image a container still runs from cannot be
  deleted, and neither can the gateway's own: every hostname would stop.
- **Monitoring** — CPU, memory, disk and network on the server page, and CPU,
  memory and network per stack summed from `docker stats` over ssh (Chart.js
  areas). The app samples every minute into SQLite and keeps a day, so the
  15m/1h/24h ranges survive a restart. Nothing runs on the server, and history
  pauses while the app is closed.

## Runtime card

The General tab's Runtime card edits the stack's own `compose.yml` — the file
stays the source of truth, hand-written keys survive the round trip byte for
byte, and a save is applied straight away. There is no separate deploy step.

- **Restart policy** — written as `restart:` on *every* service in the stack.
  `unless-stopped` (default) restarts after a crash or a host reboot but stays
  down when you stopped it yourself; `always` also comes back after a reboot when
  you had stopped it; `on-failure` only restarts a non-zero exit and never after
  a clean stop; `no` never restarts. It applies to databases too, so `always` on
  a broken postgres gives a crash loop instead of a visible stop.
- **Healthcheck path** — writes
  `test: ["CMD-SHELL", "wget -q -O- http://127.0.0.1:<port><path> || exit 1"]`
  plus a 10s interval, 3s timeout, 5 retries and 10s start period, on services
  that publish a port; the image needs `wget`. If the stack already carries a
  healthcheck Noah did not write, the card locks the path and the switch instead
  of replacing your test — delete that `healthcheck:` block in the compose editor
  to hand ownership over.
- **Containers per service** — `deploy.replicas: N` (1–20) for one compose
  service, so `up` runs N copies of it and Traefik spreads a hostname's requests
  across them. Stateless services only: a published host port
  (`ports: "8080:8080"`) cannot be bound twice, a `container_name:` cannot be
  duplicated, and two copies of a database are two databases, not a replica set.
  The card therefore hides the control for a database service and says why.

A `pull_policy:` in the compose file is respected as-is; without one, `up -d`
keeps whatever image is already on the host, so a new `:latest` needs
`docker compose pull` first.

## Templates

A template lays down a whole stack: `compose.yml`, the `.env` it reads, and any
config files it mounts. Nothing is installed on the host and nothing runs by
itself — it is the same compose write a hand-added service gets, with sensible
defaults and its secrets generated for you. The files are ordinary stack files
afterwards: edit them in the compose and environment editors like any other.

`lazypock` writes three containers into one compose file:

- `db` — `postgres:16`, named volume `<app>-db`, 1 CPU and 1 GB, healthchecked;
- `db-pool` — `ghcr.io/pgdogdev/pgdog:v0.1.69` in transaction mode on 6432 with
  `pub_sub_channel_size = 100` (so LISTEN/NOTIFY for realtime works), waiting for Postgres to report healthy,
  reading `pgdog.toml` and `users.toml` from the stack directory. It keeps a
  pool of 20 server connections so the app can open as many as it likes;
- `lazypock` — `ghcr.io/gnuzd/lazypock:latest`, waiting for the pooler, pointed
  at `db-pool:6432` rather than at Postgres, with the REST port (default 8000)
  and the Studio's gRPC port (default 7700) published.

The Postgres password is generated in the dialog (or typed) and written to
`.env` as `POSTGRES_PASSWORD` and to `users.toml` as pgdog's `password`, both
0600, both before the stack is applied — a database that first boots without its
password needs a reset, and pgdog will not start without `users.toml`.

## Host setup (Community edition)

The Community edition does not install anything on the server. Prepare the host
once over SSH as root, or as a user with passwordless sudo:

```sh
# Ubuntu/Debian: Docker Engine and the Compose plugin
curl -fsSL https://get.docker.com | sudo sh
sudo systemctl enable --now docker
sudo usermod -aG docker "$USER" # reconnect SSH so the new group applies

# noah-engine: build on the host (or use a release asset for your architecture)
git clone https://github.com/gnuzd/noah.git
cd noah
cargo build --release -p noah-engine
sudo install -m 755 target/release/noah-engine /usr/local/bin/noah-engine
```

The official build can do this from the server page with one click; the
Community build never runs that bootstrap.

## Host layout

```
/opt/noah/<service>/compose.yml          # yours, never rewritten
/opt/noah/<service>/compose.override.yml # generated: Traefik labels + noah network
/opt/noah/<service>/domains              # generated: host, target, port, wants-cert
/opt/noah/<service>/.env                  # your values, mode 600
/opt/noah/<service>/<files>               # extra files a template shipped, 0600
/opt/noah/gateway/compose.yml            # Traefik, owns :80 and :443
/opt/noah/gateway/acme/acme.json         # issued certificates, mode 600
/usr/local/bin/noah-engine               # host CLI, installed on the host
```

The gateway's compose file runs two containers: Traefik (pinned to a minor
version, currently `v3.8.2`) and a `docker-socket-proxy` that exposes only the
container, event and version endpoints. Traefik reads Docker through the proxy,
so a Traefik bug cannot create, stop or exec anything. The proxy itself still
reads the whole socket, and the gateway owns :80 and :443 — see
[SECURITY.md](SECURITY.md).

`docker compose` merges `compose.override.yml` on its own, so the gateway reaches
the containers through the `noah` network without touching your service.

The gateway takes ports 80 and 443 on the server, so nothing else may hold them.

The SSH user must be able to write `/opt/noah` and talk to the Docker socket:
either root, or a sudo user in the `docker` group. If passwordless sudo is
available Noah creates and takes ownership of `/opt/noah` itself; otherwise it
fails with the exact command to run.

Compose files are never overwritten — creating a service whose directory already
holds one is an error, not a silent replace.

## Security

Noah stores no password and no passphrase: a server row holds the hostname, the
SSH user and the path to a key file, and auth is either that key or your ssh
agent. A host key is only pinned after you confirm the fingerprint the app
showed you. What Noah can do on a server, and what it keeps on your machine, is
written down in [SECURITY.md](SECURITY.md) — read it before pointing Noah at a
host you care about.

## Development

```sh
cd app && npm install
npm run tauri dev      # desktop app with hot reload
npm run check          # svelte-check
npm run build          # frontend only

cargo test -p noah-core
cargo check -p noah
```

Server rows live in SQLite under the app data directory (`noah.db`). Services do
not: they are re-derived from the host on every scan.

Layout:

- `crates/noah-core` — store (SQLite), ssh transport, probe, service scan/write, licence verification
- `crates/noah-engine` — CLI for the host side (WIP: `--version`, `probe`)
- `crates/noah-edition` — edition seam and public `CommunityEdition`
- `app/src-tauri` — Tauri commands (library `noah_app` plus thin binary)
- `app/src` — SvelteKit UI (`lib/store.svelte.ts` is the UI state facade); `app/src/pro/` is empty here and filled only by the official build

## Known gaps

- Volumes are listed, not managed: Noah cannot snapshot, restore or detach one.
- Compose-only: a service created outside the app appears after launch or
  *Reconnect*, and `/opt/noah` is the only directory Noah looks at.
- Pull is per image, and does not redeploy: after pulling, deploy the stack to
  run the new image (`pull_policy: always` in the compose file does both on the
  next `up`).
- Older deployments written before the flat layout live under
  `/opt/noah/projects/<project>/<service>/` and are not scanned.

## Licence and plans

Noah is [AGPL-3.0-only](LICENSE). Forks that offer it to others as a service
have to publish their changes; running it for yourself, or inside your company,
does not. A commercial licence is available for companies that cannot take
AGPL-3.0. Third-party dependencies keep
their own licences, see [THIRD_PARTY.md](THIRD_PARTY.md). Pull requests from
outside the project are not accepted at the moment; issues and ideas are
welcome, see [CONTRIBUTING.md](CONTRIBUTING.md). The [name](TRADEMARK.md) is not
covered by the code licence.

The app has three plans, and the limit is how many servers and services can be
*created*. Nothing that already exists is removed, stopped or hidden.

| Plan | Servers | Services per server |
|------|---------|---------------------|
| Free | 1 | 3 |
| Pro | unlimited | unlimited |
| Team | unlimited | unlimited |

The Community edition is Free and has no licence UI. The official build is the
same app plus Pro features; it runs as Free until a key is activated, then
unlocks Pro without downloading or installing anything. Activation uses the
network once; the signed token (`NOAH2.…`) is bound to one machine and
verification stays offline, with the public key compiled into the app. An
online refresh extends the token, and a 14-day grace period covers offline use.
See
[Editions](#editions) and [docs/editions.md](docs/editions.md).

## Editions

- **Community** — this repository, built from source. Free plan, no licence UI,
  no activation. Everything needed to run services on your own servers is here.
- **Official** — one binary combining this core
  with the private Pro features (backups, alerts, sync, roles, audit log, shared
  templates, bootstrap). Pro source stays private; the official build is under
  its EULA. Pro features are locked until a licence is activated.

The seam and what stays public are documented in
[docs/editions.md](docs/editions.md).

## CI and releases

- `.github/workflows/ci.yml` tests `noah-core` and type-checks/builds the UI on
  every push; a second job builds the macOS arm64 executable (unsigned) as an
  artifact.
- `.github/workflows/release.yml` runs release-please. Write commit subjects in
  Conventional Commits (`feat:`, `fix:`, `docs:` …) — merging its release pull
  request bumps the versions in `app/package.json`, `tauri.conf.json` and both
  `Cargo.toml` files, tags the commit and drafts a GitHub release with the
  unsigned macOS arm64 executable (`noah-aarch64-apple-darwin`) attached.

Releases ship as a bare executable, not a `.dmg`/`.app`, and they are unsigned,
so macOS quarantines the download and refuses to run it. Clear the flag once:

```sh
xattr -d com.apple.quarantine noah-aarch64-apple-darwin
chmod +x noah-aarch64-apple-darwin
```
