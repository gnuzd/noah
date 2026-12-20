# Security

Noah is a desktop app that holds SSH keys' *paths*, not keys, and drives a
server over SSH plus the Docker API. This file is what that means in practice.

## Trust model

- **No password auth.** A server row stores the hostname, the SSH user and an
  optional key path. Auth is that key or your ssh agent. Older builds stored a
  password; the database is rewritten to key auth on open and the secret is
  dropped. Nothing in SQLite is encrypted, so keep it that way — do not add
  secrets to the database.
- **Host keys are pinned, the fingerprint is what you confirmed.** The dialog
  shows the fingerprint of the key the server offers *now*; pinning appends the
  key you were shown to `~/.ssh/known_hosts` and refuses if a fresh scan returns
  anything else. Key type preference is ed25519, then ECDSA, then RSA.
- **Commands are argv, not a shell string.** Hostnames, users and key paths are
  validated (no leading `-`, no shell metacharacters) and every ssh destination
  follows `--`, so a crafted server row cannot turn into an ssh option.
- **Host output is text.** Logs are rendered as plain text; terminal escapes are
  stripped before they reach the webview, and the app runs with a restrictive
  content security policy.

## What Noah can do on a server

It writes `/opt/noah` as the SSH user, runs `docker compose` against those
directories, and reads the Docker socket. That is effectively root on the host:
the Docker socket can start a privileged container that mounts the filesystem.

The gateway Noah installs owns ports 80 and 443 and talks to the Docker socket
through a `docker-socket-proxy` limited to containers, events, version and ping.
Traefik itself never mounts the socket, so a Traefik bug cannot create, stop or
exec containers — but the proxy container can still read the whole socket, and
anyone who can write the gateway's compose file can undo this.

## Official build

The Community edition does not install anything on a host: Docker, Compose and
`noah-engine` are installed by the server owner. The official build adds its
privately developed features; it is not part of this repository.

## What Noah stores locally

- `noah.db` (SQLite, app data directory): server rows (hostname, user, key path,
  probe results), deployment output, per-stack samples for the one day of
  metrics history, and the signed licence token when activated. No credentials
  or licence keys are stored.
- `~/.ssh/known_hosts`: host keys you pinned through the app.
- The app's own log/console output.

## Plan limits are client-side

The server and service limits are checked in the app, and the app is open
source, so a fork can remove them. That is a known and accepted trade-off: the
paid value is the signed builds and updates, the sync service, support and the
commercial licence — not a lock in the binary.

## Reporting

Open a private security advisory on
[github.com/gnuzd/noah](https://github.com/gnuzd/noah/security/advisories/new)
rather than a public issue. Include the version, what you did, and what you saw.
