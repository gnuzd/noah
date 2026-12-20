# Contributing

Noah is open source under [AGPL-3.0-only](LICENSE), but the project does **not
accept pull requests from outside the project** at the moment. The maintainer
also offers Noah under a commercial licence, and that is only possible while all
the copyright in the code is in one pair of hands.

## What is welcome

- **Bug reports** — [open an issue](https://github.com/gnuzd/noah/issues/new/choose).
- **Feature requests and ideas** — same place, different template.
- **Questions and feedback** — an issue is fine.
- **Security problems** — never in a public issue. See [SECURITY.md](SECURITY.md).

## A good bug report

1. The app version (shown in the sidebar footer) and your OS.
2. What you did, step by step, and what you expected.
3. What happened instead — a screenshot or the exact message helps.
4. Relevant log output with secrets removed: no hostnames, IPs, tokens, keys or
   `.env` contents.

## Ideas

Suggestions posted in issues may be used in the project without obligation or
payment.

## This may change

A contributor agreement will be introduced before outside pull requests are
accepted, so the policy can open up later without the licensing getting murky.

## Working on Noah (maintainers)

```sh
cargo fmt --all --check
cargo clippy -p noah-core --all-targets -- -D warnings
cargo test -p noah-core
cd app && bun run check && bun run build
```

Read [SECURITY.md](SECURITY.md) before touching ssh, host keys, the gateway or
anything that stores a secret. Commit subjects follow
[Conventional Commits](https://www.conventionalcommits.org/) — release-please
turns them into the changelog.
