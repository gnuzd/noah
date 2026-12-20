# Editions and the extension seam

Noah has one public core and one official build. The official build is the
same app plus the privately implemented Pro features; it runs as Free until a
valid licence is activated, and activating a key unlocks Pro without
downloading or reinstalling anything.

## What belongs where

| Public (`noah`) | Private (`noah-pro`) |
|---|---|
| Server, service, environment, image, domain, gateway, monitoring | Backups, alerts, sync client and server |
| `noah-engine`, local templates and pool config | Bootstrap, roles, audit log, shared templates |
| UI shell, Free plan limits, licence verification (public keys only), machine ID | Activation client, license server, admin tool |
| | Issuer keys, signing keys, release pipeline |

The public repository never depends on a private crate and contains no signing
keys, admin tokens or license-server code.

## Rust seam

`crates/noah-edition` defines the `Edition` trait:

```rust
pub trait Edition: Send + Sync {
    fn name(&self) -> &'static str;
    fn features(&self) -> FeatureSet;
    fn register_commands(&self, builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry>;
    fn on_start(&self, ctx: &AppContext);
    fn license_actions(&self) -> Option<Box<dyn LicenseActions>>;
    async fn invoke(&self, command: &str, args: serde_json::Value) -> Result<serde_json::Value, String>;
}
```

`app/src-tauri` is a library plus a thin binary:

```rust
// main.rs
noah_app::run(Box::new(noah_edition::CommunityEdition))
```

The official build has its own thin binary that calls
`noah_app::run(Box::new(ProEdition))`.

Tauri cannot compose two `invoke_handler` closures, so the app registers one
generic command, `edition_invoke(command, args)`, which forwards to
`Edition::invoke`. Pro commands live behind that dispatcher.

`get_edition` returns `{ name, features, canActivate }`. The frontend renders a
feature only when its id is in `features`; unbuilt features have no UI.

Every Pro command must call the licence gate in Rust at entry and again where
the work happens. Hiding a button is not a gate.

## Frontend seam

The public app loads optional modules from `app/src/pro/**/index.ts` with
`import.meta.glob("../pro/**/index.ts", { eager: false })`. The folder contains
only a `README.md` in this repository, so the Community build compiles without
private code.

A module registers components through `registerExtension({ slot, component })`
for the `plan`, `settings`, `tab` and `runtime` slots. The official build
mounts its `ui/` folder into `app/src/pro/` at build time.

## Server-checked features

Features that need the server (sync, hosted backup storage, alert delivery) are
re-checked by the license server on every call, so patching the binary does
not unlock them. Local-only features (for example local backups or bootstrap)
can be patched by a determined user; the source stays private and the compiled
code ships under the EULA.

## Known limits

- Machine binding discourages casual key sharing; it is not DRM. The public
  core is open source, so a fork can remove the limits and checks. The paid
  value is the Pro features, signed builds, updates, support and the commercial
  licence.
- The public source builds the Community edition only: no license activation UI
  and no issuer. The official build is the only one that can activate a key.
- A key is bound to one machine by default (configurable activations per key).
  The issuer signing key lives only in the private repository and is never
  committed; production keys must be generated and backed up by the owner.
- The official binary is downloadable by anyone, so a determined person can
  patch local-only Pro features. Server-checked features cannot be unlocked
  that way. The Pro source stays private, but its compiled code ships in the
  binary and is protected by the EULA and by effort, not secrecy.
- Hardware or OS reinstalls can change the machine ID. Deactivate first, or
  support uses `reset` on the license server.
- Offline machines keep working until the token expires plus the 14-day grace
  period. Revocation takes effect at the next refresh or at expiry.
