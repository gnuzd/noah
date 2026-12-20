# Third-party licences

Noah is AGPL-3.0-only. It also bundles open-source dependencies (Rust crates,
npm packages, fonts, icons) that stay under their own licences — mostly MIT and
Apache-2.0. Those licences are untouched; nothing here relicenses them.

List them yourself:

```sh
cargo install cargo-about cargo-license   # once
cargo license                             # Rust: name + licence per crate
cd app && bunx license-checker --summary  # frontend
```

A dependency whose licence cannot be combined with AGPL-3.0 (for example a
proprietary one, or GPL-2.0-only) is a problem to fix, not something to ignore.
None are known today.
