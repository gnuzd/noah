use noah_core::license::{self, Action, Plan, Usage};
use noah_core::machine;
use noah_core::store::{Auth, Server, Store};
use noah_edition::{AppContext, Edition, EditionInfo};
use std::sync::{Mutex, MutexGuard};

/// A poisoned lock means some other command panicked mid-write. The database is
/// still usable, so the guard is taken back instead of panicking every later
/// command: one bad job must not brick the window.
trait Locked<T> {
    fn guard(&self) -> MutexGuard<'_, T>;
}

impl<T> Locked<T> for Mutex<T> {
    fn guard(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|poison| poison.into_inner())
    }
}
use tauri::{Emitter, Manager};

/// One live follow. The id lets a late `stop_logs` miss: switching the
/// container filter fires a stop and a start, and they can arrive in either
/// order.
struct Stream {
    id: u64,
    child: std::process::Child,
}

struct App {
    store: Mutex<Store>,
    /// App data dir: holds local credentials such as `github.json`.
    data_dir: std::path::PathBuf,
    edition: Box<dyn Edition>,
    machine: machine::MachineId,
    /// Follow streams keyed by "server/service"; the child is kept so the user
    /// can stop it without waiting for the remote tail to end.
    streams: Mutex<std::collections::HashMap<String, Stream>>,
    next_stream: std::sync::atomic::AtomicU64,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewServer {
    name: String,
    host: String,
    port: u16,
    user: String,
    /// path to a private key; empty means the user's ssh agent
    secret: Option<String>,
}

#[tauri::command]
fn servers(app: tauri::State<App>) -> Result<Vec<Server>, String> {
    app.store.guard().servers().map_err(into_string)
}

#[tauri::command]
async fn add_server(app: tauri::State<'_, App>, input: NewServer) -> Result<Server, String> {
    // Checked before the probe: a refused add costs no ssh round trip.
    let plan = plan_in_force(&app)?;
    let servers = app.store.guard().servers().map_err(into_string)?.len() as u32;
    license::check_can_create(
        plan,
        Usage {
            servers,
            services: 0,
        },
        Action::Server,
    )
    .map_err(into_string)?;

    let server = Server {
        id: format!(
            "srv-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_millis())
                .unwrap_or_default()
        ),
        name: input.name,
        host: input.host,
        port: input.port,
        user: input.user,
        auth: Auth::Key {
            path: input.secret.filter(|path| !path.is_empty()),
        },
        probe: None,
        hook_host: None,
    };
    // Check the connection first: nothing is stored unless the host answers.
    let probed = save(&app, server, false)?;
    Ok(probed)
}

#[tauri::command]
async fn update_server(
    app: tauri::State<'_, App>,
    id: String,
    input: NewServer,
) -> Result<Server, String> {
    // Scoped: `save` probes over ssh and then takes the same lock.
    let existing = {
        let store = app.store.guard();
        store
            .servers()
            .map_err(into_string)?
            .into_iter()
            .find(|server| server.id == id)
            .ok_or_else(|| format!("unknown server {id}"))?
    };
    let auth = match input.secret.as_deref() {
        Some(secret) if !secret.is_empty() => Auth::Key {
            path: Some(secret.to_string()),
        },
        _ => existing.auth,
    };
    let server = Server {
        id: existing.id,
        name: input.name,
        host: input.host,
        port: input.port,
        user: input.user,
        auth,
        probe: existing.probe,
        hook_host: existing.hook_host,
    };
    save(&app, server, true)
}

#[derive(serde::Serialize)]
struct HostKeyView {
    fingerprint: Option<String>,
    key_type: Option<String>,
    known: bool,
}

/// Fingerprint the host presents right now — call before saving so the user can
/// compare it with what their provider shows.
#[tauri::command]
async fn host_key(input: NewServer) -> Result<HostKeyView, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let key = noah_core::hostkey::fingerprint(&temp_server(input));
        HostKeyView {
            fingerprint: key.fingerprint,
            key_type: key.key_type,
            known: key.known,
        }
    })
    .await
    .map_err(|error| error.to_string())
}

/// Pins the confirmed key in `~/.ssh/known_hosts`. The fingerprint the dialog
/// displayed is required: a key that changed between the two scans is refused.
#[tauri::command]
async fn trust_host_key(input: NewServer, fingerprint: String) -> Result<(), String> {
    if fingerprint.trim().is_empty() {
        return Err("no fingerprint to confirm".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        noah_core::hostkey::trust(&temp_server(input), &fingerprint).map_err(into_string)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Every command that talks to a host goes through here. SSH is blocking, and a
/// synchronous command runs on the UI thread: the window would freeze for the
/// whole round trip, so no button could even repaint into its working state.
async fn on_host<T, E, F>(state: tauri::State<'_, App>, id: String, work: F) -> Result<T, String>
where
    F: FnOnce(Server) -> Result<T, E> + Send + 'static,
    E: std::fmt::Display + Send + 'static,
    T: Send + 'static,
{
    let server = {
        let store = state.store.guard();
        find_server(&store, &id)?
    };
    tauri::async_runtime::spawn_blocking(move || work(server))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

fn temp_server(input: NewServer) -> Server {
    Server {
        id: "pending".into(),
        name: input.name,
        host: input.host,
        port: input.port,
        user: input.user,
        auth: Auth::Key {
            path: input.secret.filter(|path| !path.is_empty()),
        },
        probe: None,
        hook_host: None,
    }
}

/// Probes first, writes second, so a typo in the host never leaves a dead
/// server in the list.
fn save(app: &tauri::State<'_, App>, mut server: Server, update: bool) -> Result<Server, String> {
    let probe = noah_core::probe_only(&server).map_err(into_string)?;
    server.probe = Some(serde_json::to_value(&probe).map_err(into_string)?);
    let store = app.store.guard();
    if update {
        store.update_server(&server).map_err(into_string)?;
    } else {
        store.add_server(&server).map_err(into_string)?;
    }
    Ok(server)
}

/// Connects over ssh and records what the host can do (docker, ports, disk).
#[tauri::command]
async fn probe_server(app: tauri::State<'_, App>, id: String) -> Result<Server, String> {
    // The lock is released before the probe: an ssh round trip can take seconds
    // and every other command needs the same store.
    let server = {
        let store = app.store.guard();
        find_server(&store, &id)?
    };
    let probed = tauri::async_runtime::spawn_blocking(move || noah_core::probe_only(&server))
        .await
        .map_err(|error| error.to_string())?
        .map_err(into_string)?;
    let value = serde_json::to_value(&probed).map_err(into_string)?;
    {
        let store = app.store.guard();
        store.set_probe(&id, &value).map_err(into_string)?;
        find_server(&store, &id)
    }
}

fn find_server(store: &Store, id: &str) -> Result<Server, String> {
    store
        .servers()
        .map_err(into_string)?
        .into_iter()
        .find(|server| server.id == id)
        .ok_or_else(|| format!("unknown server {id}"))
}

/// Reads compose files and container state from the host. Nothing is kept
/// locally: the host tree is the source of truth.
#[tauri::command]
async fn scan_services(
    app: tauri::State<'_, App>,
    id: String,
) -> Result<noah_core::services::Scan, String> {
    on_host(app, id, |server| noah_core::services::scan(&server)).await
}

/// Every image on the host, with the ones no container uses marked. Read only:
/// nothing here pulls or deletes.
#[tauri::command]
async fn list_images(
    app: tauri::State<'_, App>,
    id: String,
) -> Result<Vec<noah_core::services::Image>, String> {
    on_host(app, id, |server| noah_core::services::images(&server)).await
}

/// Deletes images by id, refusing any a container still runs from.
#[tauri::command]
async fn remove_images(
    app: tauri::State<'_, App>,
    id: String,
    images: Vec<String>,
) -> Result<(), String> {
    on_host(app, id, move |server| {
        noah_core::services::remove_images(&server, &images)
    })
    .await
}

/// Pulls one image by reference. The stack has to be redeployed to run it.
#[tauri::command]
async fn pull_image(
    app: tauri::State<'_, App>,
    id: String,
    reference: String,
) -> Result<String, String> {
    on_host(app, id, move |server| {
        noah_core::services::pull_image(&server, &reference)
    })
    .await
}

/// Writes the compose file only; starting the stack stays a manual step.
#[tauri::command]
async fn create_service(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
) -> Result<(), String> {
    // The one place a service comes into being, so the one place a limit is
    // checked. Editing, deploying and removing an existing service never ask.
    let server = {
        let store = app.store.guard();
        find_server(&store, &id)?
    };
    check_service_room(&app, &server).await?;
    on_host(app, id, move |server| {
        noah_core::services::create(&server, &service)
    })
    .await
}

/// The plan in force. Read per call: one row, and a stale cache is the kind of
/// bug that shows the wrong plan after activation.
fn plan_in_force(app: &App) -> Result<Plan, String> {
    let store = app.store.guard();
    let key = store.license().map_err(into_string)?;
    Ok(license::evaluate(key.as_deref(), unix_now(), &app.machine.mid).plan)
}

/// Counts the server's services before a create. Only the Free plan has a
/// limit, so only it pays for the scan; a paid plan returns before touching the
/// host. A failed scan lets the create run: it will fail on the same
/// connection, and a limit must not report a network error as a plan problem.
async fn check_service_room(app: &tauri::State<'_, App>, server: &Server) -> Result<(), String> {
    let plan = plan_in_force(app)?;
    if plan.limits().services.is_none() {
        return Ok(());
    }
    let server = server.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let services = noah_core::services::scan(&server)
            .map(|scan| scan.services.len() as u32)
            .unwrap_or_default();
        license::check_can_create(
            plan,
            Usage {
                servers: 0,
                services,
            },
            Action::Service,
        )
        .map_err(into_string)
    })
    .await
    .map_err(into_string)?
}

fn check_room(plan: Plan, services: u32) -> Result<(), String> {
    license::check_can_create(
        plan,
        Usage {
            servers: 0,
            services,
        },
        Action::Service,
    )
    .map_err(into_string)
}

/// A new git service takes one slot; turning previews on needs one more for the
/// preview service. Editing a service with previews already on never asks.
fn check_source_service_room(
    plan: Plan,
    services: &[noah_core::services::ScannedService],
    service: &str,
    source: &noah_core::apps::Source,
) -> Result<(), String> {
    if plan.limits().services.is_none() {
        return Ok(());
    }
    let count = services.len() as u32;
    let existing = services.iter().find(|entry| entry.service == service);
    match existing {
        None => {
            check_room(plan, count)?;
            if source.previews {
                check_room(plan, count + 1)?;
            }
        }
        Some(entry) => {
            let had_previews = entry
                .source
                .as_deref()
                .and_then(noah_core::apps::parse_source)
                .is_some_and(|source| source.previews);
            if source.previews && !had_previews {
                let has_preview = services.iter().any(|entry| {
                    entry.service.starts_with(&format!("{service}-")) && entry.source.is_some()
                });
                if !has_preview {
                    check_room(plan, count)?;
                }
            }
        }
    }
    Ok(())
}

/// A preview is a service of its own, so adding one takes a plan slot.
fn check_preview_room(
    plan: Plan,
    server: &Server,
    service: &str,
    branch: &str,
) -> Result<(), String> {
    if plan.limits().services.is_none() {
        return Ok(());
    }
    let Some(name) = noah_core::apps::preview_name(service, branch) else {
        return Ok(());
    };
    let Ok(scan) = noah_core::services::scan(server) else {
        return Ok(());
    };
    if scan.services.iter().any(|entry| entry.service == name) {
        return Ok(());
    }
    check_room(plan, scan.services.len() as u32)
}

/// What the Plan section shows: the plan in force, why, and what it includes.
#[tauri::command]
fn license_state(app: tauri::State<App>) -> Result<license::LicenseState, String> {
    let store = app.store.guard();
    let key = store.license().map_err(into_string)?;
    Ok(license::evaluate(
        key.as_deref(),
        unix_now(),
        &app.machine.mid,
    ))
}

/// What the frontend needs to decide which edition UI to show.
#[tauri::command]
fn get_edition(app: tauri::State<App>) -> EditionInfo {
    EditionInfo {
        name: app.edition.name(),
        features: app.edition.features().names().to_vec(),
        can_activate: app.edition.can_activate(),
    }
}

/// The short, non-reversible machine id shown in the Plan section.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MachineInfo {
    id: String,
    weak: bool,
}

#[tauri::command]
fn get_machine_id(app: tauri::State<App>) -> MachineInfo {
    MachineInfo {
        id: machine::short(&app.machine.mid),
        weak: app.machine.weak,
    }
}

/// Stores a token only if this build can verify it and it belongs to this
/// machine: a typo must not replace a working token, and an unverified row
/// would show as activated in the UI. Community has no activation client.
#[tauri::command]
async fn activate_license(
    app: tauri::State<'_, App>,
    key: String,
    label: Option<String>,
) -> Result<license::LicenseState, String> {
    let actions = app
        .edition
        .license_actions()
        .ok_or_else(|| "activation is available in the official Noah download".to_string())?;
    let token = actions
        .activate(
            key.trim(),
            &app.machine.mid,
            env!("CARGO_PKG_VERSION"),
            label.as_deref(),
        )
        .await?;
    let verified = license::verify(&token, license::TRUSTED_KEYS).map_err(into_string)?;
    if verified.mid.as_deref() != Some(app.machine.mid.as_str()) {
        return Err("the licence token is bound to a different machine".to_string());
    }
    app.store
        .guard()
        .set_license(Some(&token))
        .map_err(into_string)?;
    Ok(license::evaluate(
        Some(&token),
        unix_now(),
        &app.machine.mid,
    ))
}

/// Releases the activation on the server before dropping the local token.
/// Community has nothing to release, so it only clears the stored token.
#[tauri::command]
async fn deactivate_license(app: tauri::State<'_, App>) -> Result<license::LicenseState, String> {
    let token = app.store.guard().license().map_err(into_string)?;
    if let (Some(actions), Some(token)) = (app.edition.license_actions(), token) {
        actions.deactivate(&token, &app.machine.mid).await?;
    }
    app.store.guard().set_license(None).map_err(into_string)?;
    Ok(license::evaluate(None, unix_now(), &app.machine.mid))
}

/// Generic entry point for edition-specific commands. Tauri cannot compose
/// `invoke_handler` closures, so the official build dispatches through here.
#[tauri::command]
async fn edition_invoke(
    app: tauri::State<'_, App>,
    command: String,
    args: serde_json::Value,
) -> Result<serde_json::Value, String> {
    app.edition.invoke(&command, args).await
}

/// Compose's own opinion on the text in the editor, before it is saved.
#[tauri::command]
async fn check_compose(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
    compose: String,
) -> Result<Vec<String>, String> {
    on_host(app, id, move |server| {
        noah_core::services::validate_compose(&server, &service, &compose)
    })
    .await
}

/// Rewrites a compose file from the app editor and reconciles the stack.
#[tauri::command]
async fn write_compose(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
    compose: String,
) -> Result<(), String> {
    on_host(app, id, move |server| {
        noah_core::services::update_compose(&server, &service, &compose)
    })
    .await
}

/// Writes the service `.env` next to its compose file. Compose fills `${VAR}`
/// from it, so the stack is reapplied afterwards to apply the values.
#[tauri::command]
async fn write_env(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
    env: String,
) -> Result<(), String> {
    on_host(app, id, move |server| {
        noah_core::services::write_env(&server, &service, &env)
    })
    .await
}

/// Writes the files this app owns beside a service's compose file: the `database`
/// marker that tells a later scan what the service is, and the pool's config.
#[tauri::command]
async fn write_files(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
    files: std::collections::HashMap<String, String>,
) -> Result<(), String> {
    on_host(app, id, move |server| {
        let files: Vec<(String, String)> = files.into_iter().collect();
        noah_core::services::write_files(&server, &service, &files)
    })
    .await
}

/// Opens a published port to the addresses it should accept. The reply is the
/// firewall's own word — rules added under an inactive firewall enforce nothing,
/// and the app says so rather than implying the port is filtered.
#[tauri::command]
async fn allow_port(
    app: tauri::State<'_, App>,
    id: String,
    port: u16,
    allow: Vec<String>,
) -> Result<String, String> {
    on_host(app, id, move |server| {
        noah_core::services::allow_port(&server, port, &allow)
    })
    .await
}

/// `compose restart` for one stack: the containers keep their volumes, env and
/// image, so this is the cheap way to pick up an env change that compose re-reads.
#[tauri::command]
async fn restart_service(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
) -> Result<String, String> {
    on_host(app, id, move |server| {
        noah_core::services::restart(&server, &service)
    })
    .await
}

/// `compose stop` for one stack: the containers keep their volumes, env and
/// image, so `start` brings the same stack back.
#[tauri::command]
async fn stop_service(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
) -> Result<String, String> {
    on_host(app, id, move |server| {
        noah_core::services::stop(&server, &service)
    })
    .await
}

#[tauri::command]
async fn start_service(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
) -> Result<String, String> {
    on_host(app, id, move |server| {
        noah_core::services::start(&server, &service)
    })
    .await
}

/// `compose up` for a stack that is already on the host. Compose's lines stream
/// to `service-job` and the run is recorded either way, so a failed deploy
/// still shows up in the Deployments tab.
#[tauri::command]
fn deploy_service(
    app: tauri::AppHandle,
    state: tauri::State<'_, App>,
    id: String,
    service: String,
) -> Result<(), String> {
    let server = {
        let store = state.store.guard();
        find_server(&store, &id)?
    };
    deploy_in_background(&app, &id, &server, &service);
    Ok(())
}

/// `compose up` on a worker thread, streaming lines to `service-job` and
/// recording the run either way.
fn deploy_in_background(app: &tauri::AppHandle, id: &str, server: &Server, service: &str) {
    let app = app.clone();
    let id = id.to_string();
    let server = server.clone();
    let service = service.to_string();
    std::thread::spawn(move || {
        let token = app
            .try_state::<App>()
            .and_then(|state| noah_core::github::token(&state.data_dir.join("github.json")).ok());
        let result =
            noah_core::services::deploy_stream(&server, &service, token.as_deref(), |line| {
                emit_job(
                    &app,
                    &id,
                    &service,
                    serde_json::json!({ "action": "deploy", "line": line }),
                )
            });
        let done = match result {
            Ok((run, error)) => {
                if let Some(state) = app.try_state::<App>() {
                    let _ = state.store.guard().record_deployment(&id, &service, &run);
                }
                serde_json::json!({ "action": "deploy", "done": true, "ok": error.is_none(), "error": error, "run": run })
            }
            Err(error) => {
                serde_json::json!({ "action": "deploy", "done": true, "ok": false, "error": error.to_string() })
            }
        };
        emit_job(&app, &id, &service, done);
    });
}

/// Saves a git-compose or branch-built app service. The repository is synced
/// to the chosen branch on the host; `deploy_service` then builds and starts it.
#[tauri::command]
async fn save_source(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
    source: noah_core::apps::Source,
    token: Option<String>,
) -> Result<(), String> {
    let server = {
        let store = app.store.guard();
        find_server(&store, &id)?
    };
    let dir = app.data_dir.clone();
    let plan = plan_in_force(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let token = token.or_else(|| noah_core::github::token(&dir.join("github.json")).ok());
        if let Ok(scan) = noah_core::services::scan(&server) {
            check_source_service_room(plan, &scan.services, &service, &source)?;
        }
        noah_core::apps::save_source(&server, &service, &source, token.as_deref())
            .map_err(into_string)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The free-plan service count for one server, so the UI can explain why a
/// preview switch or add button is disabled before the host refuses. `None` on
/// paid plans, and when the scan fails (the backend still enforces the limit).
#[tauri::command]
async fn service_room(app: tauri::State<'_, App>, id: String) -> Result<Option<u32>, String> {
    let plan = plan_in_force(&app)?;
    if plan.limits().services.is_none() {
        return Ok(None);
    }
    let server = {
        let store = app.store.guard();
        find_server(&store, &id)?
    };
    tauri::async_runtime::spawn_blocking(move || {
        noah_core::services::scan(&server)
            .map(|scan| Some(scan.services.len() as u32))
            .unwrap_or(None)
    })
    .await
    .map_err(|e| e.to_string())
}

/// Installs the shared webhook receiver behind the gateway and remembers its
/// hostname on the server, so later ticks know where hooks arrive.
#[tauri::command]
async fn install_hooks(app: tauri::State<'_, App>, id: String, host: String) -> Result<(), String> {
    let server = {
        let store = app.store.guard();
        find_server(&store, &id)?
    };
    let host_checked = host.clone();
    let server_for_work = server.clone();
    tauri::async_runtime::spawn_blocking(move || {
        noah_core::apps::install_hooks(&server_for_work, &host_checked)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(into_string)?;
    app.store
        .guard()
        .set_hook_host(&id, Some(host.trim()))
        .map_err(into_string)?;
    Ok(())
}

fn github_file(app: &tauri::State<'_, App>) -> std::path::PathBuf {
    app.data_dir.join("github.json")
}

/// Rewrites a service's git credential helper with a fresh GitHub App token,
/// because installation tokens expire after an hour. Other remotes are left alone.
fn refresh_source_token(github: &std::path::Path, server: &Server, service: &str) {
    let Ok(token) = noah_core::github::token(github) else {
        return;
    };
    let Ok(Some(source)) = noah_core::apps::read_source(server, service) else {
        return;
    };
    if noah_core::apps::github_repo(&source.repo).is_some() {
        let _ = noah_core::apps::refresh_token(server, service, &token);
    }
}

#[tauri::command]
async fn github_status(
    app: tauri::State<'_, App>,
) -> Result<noah_core::github::GithubStatus, String> {
    noah_core::github::status(&github_file(&app)).map_err(into_string)
}

/// Creates the GitHub App through the manifest flow (or finishes installing an
/// existing one), opening GitHub in the browser.
#[tauri::command]
async fn github_connect(
    app: tauri::State<'_, App>,
) -> Result<noah_core::github::GithubStatus, String> {
    let file = github_file(&app);
    tauri::async_runtime::spawn_blocking(move || noah_core::github::connect(&file))
        .await
        .map_err(|e| e.to_string())?
        .map_err(into_string)
}

#[tauri::command]
async fn github_refresh(
    app: tauri::State<'_, App>,
) -> Result<noah_core::github::GithubStatus, String> {
    let file = github_file(&app);
    tauri::async_runtime::spawn_blocking(move || noah_core::github::refresh(&file))
        .await
        .map_err(|e| e.to_string())?
        .map_err(into_string)
}

#[tauri::command]
async fn github_disconnect(
    app: tauri::State<'_, App>,
) -> Result<noah_core::github::GithubStatus, String> {
    let file = github_file(&app);
    tauri::async_runtime::spawn_blocking(move || noah_core::github::disconnect(&file))
        .await
        .map_err(|e| e.to_string())?
        .map_err(into_string)
}

#[tauri::command]
async fn github_repos(
    app: tauri::State<'_, App>,
) -> Result<Vec<noah_core::github::GithubRepo>, String> {
    let file = github_file(&app);
    tauri::async_runtime::spawn_blocking(move || noah_core::github::repos(&file))
        .await
        .map_err(|e| e.to_string())?
        .map_err(into_string)
}

#[tauri::command]
async fn github_branches(app: tauri::State<'_, App>, repo: String) -> Result<Vec<String>, String> {
    let file = github_file(&app);
    tauri::async_runtime::spawn_blocking(move || noah_core::github::branches(&file, &repo))
        .await
        .map_err(|e| e.to_string())?
        .map_err(into_string)
}

/// Creates/updates the repository webhook using the connected GitHub App and
/// stores a fresh shared secret on the host. No token is typed by the user.
#[tauri::command]
async fn enable_github_deploy(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
    host: String,
) -> Result<(), String> {
    let server = {
        let store = app.store.guard();
        find_server(&store, &id)?
    };
    let file = github_file(&app);
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let token = noah_core::github::token(&file).map_err(into_string)?;
        let source = noah_core::apps::read_source(&server, &service)
            .map_err(into_string)?
            .ok_or_else(|| format!("{service} is not built from a repository"))?;
        let secret = noah_core::github::generate_secret();
        noah_core::apps::set_hook_secret(&server, &service, &secret).map_err(into_string)?;
        noah_core::apps::connect_github(&server, &service, &source, &host, &secret, &token)
            .map_err(into_string)?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Drains the webhook receiver's queue: pushes to the configured branch
/// deploy the main service when auto-deploy is on, and pull requests targeting
/// that branch deploy a preview when previews are on.
fn run_hooks(handle: &tauri::AppHandle) {
    let Some(state) = handle.try_state::<App>() else {
        return;
    };
    let plan = match plan_in_force(&state) {
        Ok(plan) => plan,
        Err(_) => return,
    };
    let servers = match state.store.guard().servers() {
        Ok(servers) => servers,
        Err(_) => return,
    };
    for server in servers {
        if server.hook_host.is_none() {
            continue;
        }
        let queued = match noah_core::apps::take_queued_branches(&server) {
            Ok(queued) => queued,
            Err(_) => continue,
        };
        for hook in queued {
            let Some(source) = noah_core::apps::read_source(&server, &hook.service)
                .ok()
                .flatten()
            else {
                continue;
            };
            match hook.base {
                Some(base) => {
                    if base != source.branch || !source.previews {
                        continue;
                    }
                    if check_preview_room(plan, &server, &hook.service, &hook.branch).is_err() {
                        continue;
                    }
                    refresh_source_token(&github_file(&state), &server, &hook.service);
                    if let Ok(preview) =
                        noah_core::apps::save_preview(&server, &hook.service, &hook.branch)
                    {
                        deploy_in_background(handle, &server.id, &server, &preview);
                    }
                }
                None => {
                    if hook.branch == source.branch && source.auto_deploy {
                        deploy_in_background(handle, &server.id, &server, &hook.service);
                    }
                }
            }
        }
    }
}

#[tauri::command]
fn deployments(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
) -> Result<Vec<noah_core::services::Deployment>, String> {
    let store = app.store.guard();
    store.deployments(&id, &service).map_err(into_string)
}

/// One live sample of the host's CPU, memory and disk.
#[tauri::command]
async fn server_metrics(
    app: tauri::State<'_, App>,
    id: String,
) -> Result<noah_core::metrics::Metrics, String> {
    let server = {
        let store = app.store.guard();
        find_server(&store, &id)?
    };
    noah_core::metrics::collect(&server).map_err(into_string)
}

/// Stored samples for one stack, `seconds` back. The tab asks for 15m/1h/24h.
#[tauri::command]
fn service_metrics(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
    seconds: u64,
) -> Result<Vec<noah_core::services::Sample>, String> {
    let store = app.store.guard();
    store
        .samples(&id, &service, unix_now().saturating_sub(seconds))
        .map_err(into_string)
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

/// Samples every stack once a minute, for the day of history the Monitoring tab
/// shows. Nothing is installed on the server; a closed app simply stops sampling.
fn sample_stacks(app: &App) {
    let servers = match app.store.guard().servers() {
        Ok(servers) => servers,
        Err(_) => return,
    };
    let at = unix_now();
    for server in servers {
        if let Ok(rows) = noah_core::services::stats_all(&server) {
            let _ = app.store.guard().add_samples(&server.id, at, &rows);
        }
    }
    let _ = app.store.guard().prune_samples(at.saturating_sub(86_400));
}

/// Recent log lines from a stack, or from a single compose service in it.
#[tauri::command]
async fn service_logs(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
    tail: Option<u32>,
    target: Option<String>,
) -> Result<String, String> {
    on_host(app, id, move |server| {
        noah_core::services::logs(&server, &service, tail.unwrap_or(200), target.as_deref())
    })
    .await
}

/// Streams `docker compose logs -f` into the `service-log` event until
/// `stop_logs` (or the connection dropping) ends it.
#[tauri::command]
fn start_logs(
    app: tauri::AppHandle,
    state: tauri::State<'_, App>,
    id: String,
    service: String,
    target: Option<String>,
) -> Result<u64, String> {
    let server = {
        let store = state.store.guard();
        find_server(&store, &id)?
    };
    let key = format!("{id}/{service}");
    let stream_id = state
        .next_stream
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    // Changing the container filter restarts the stream; kill the old tail so
    // two ssh sessions never write into the same key.
    if let Some(old) = state.streams.guard().remove(&key) {
        let mut old = old.child;
        let _ = old.kill();
        let _ = old.wait();
    }

    let script = noah_core::services::logs_script(&service, 200, target.as_deref(), true)
        .map_err(into_string)?;
    let mut child = noah_core::ssh::spawn(&server, &script).map_err(into_string)?;
    let stdout = child.stdout.take().ok_or("ssh produced no stdout")?;
    state.streams.guard().insert(
        key.clone(),
        Stream {
            id: stream_id,
            child,
        },
    );

    let app = app.clone();
    let service = service.clone();
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader};
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let line = noah_core::strip_ansi(&line);
            let _ = app.emit(
                "service-log",
                serde_json::json!({
                    "server": id, "service": service, "line": line, "token": stream_id
                }),
            );
        }
        // A newer follow may have replaced this one: leave its stream alone.
        let still_current = app
            .try_state::<App>()
            .map(|state| {
                let mut streams = state.streams.guard();
                if streams
                    .get(&key)
                    .is_some_and(|stream| stream.id == stream_id)
                {
                    streams.remove(&key);
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if still_current {
            let _ = app.emit(
                "service-log",
                serde_json::json!({
                    "server": id, "service": service, "done": true, "token": stream_id
                }),
            );
        }
    });
    Ok(stream_id)
}

#[tauri::command]
fn stop_logs(state: tauri::State<'_, App>, id: String, service: String, token: u64) {
    let key = format!("{id}/{service}");
    let mut streams = state.streams.guard();
    if streams.get(&key).is_some_and(|stream| stream.id == token)
        && let Some(mut stream) = streams.remove(&key)
    {
        let _ = stream.child.kill();
        let _ = stream.child.wait();
    }
}

/// Saves hostnames and their Traefik labels, then recreates the stack so the
/// gateway routes them.
#[tauri::command]
async fn save_domains(
    app: tauri::State<'_, App>,
    id: String,
    service: String,
    domains: Vec<noah_core::services::Domain>,
) -> Result<(), String> {
    on_host(app, id, move |server| {
        noah_core::services::save_domains(&server, &service, &domains)
    })
    .await
}

/// Stops and deletes one stack, streaming compose's own progress lines to
/// `service-job` events. It runs off-thread so the UI can navigate away and the
/// result still arrives as a toast.
#[tauri::command]
fn remove_service(
    app: tauri::AppHandle,
    state: tauri::State<'_, App>,
    id: String,
    service: String,
    volumes: bool,
    images: bool,
    force: bool,
) -> Result<(), String> {
    let server = {
        let store = state.store.guard();
        find_server(&store, &id)?
    };
    std::thread::spawn(move || {
        let result = noah_core::services::delete_service_stream(
            &server,
            &service,
            volumes,
            images,
            force,
            |line| emit_job(&app, &id, &service, serde_json::json!({ "line": line })),
        );
        let done = match result {
            Ok(()) => serde_json::json!({ "done": true, "ok": true }),
            Err(error) => {
                serde_json::json!({ "done": true, "ok": false, "error": error.to_string() })
            }
        };
        emit_job(&app, &id, &service, done);
    });
    Ok(())
}

/// Stops and removes one compose service's containers (every replica), streaming
/// compose's lines to `service-job`. Runs off-thread like `remove_service`.
#[tauri::command]
fn remove_containers(
    app: tauri::AppHandle,
    state: tauri::State<'_, App>,
    id: String,
    service: String,
    target: String,
    images: bool,
    volumes: bool,
) -> Result<(), String> {
    let server = {
        let store = state.store.guard();
        find_server(&store, &id)?
    };
    let job_target = target.clone();
    std::thread::spawn(move || {
        let result = noah_core::services::remove_containers_stream(
            &server,
            &service,
            &target,
            images,
            volumes,
            |line| {
                emit_job(
                    &app,
                    &id,
                    &service,
                    serde_json::json!({ "action": "remove", "target": &job_target, "line": line }),
                )
            },
        );
        let done = match result {
            Ok(()) => {
                serde_json::json!({ "action": "remove", "target": &job_target, "done": true, "ok": true })
            }
            Err(error) => serde_json::json!({
                "action": "remove",
                "target": &job_target,
                "done": true,
                "ok": false,
                "error": error.to_string()
            }),
        };
        emit_job(&app, &id, &service, done);
    });
    Ok(())
}

fn emit_job(app: &tauri::AppHandle, server: &str, service: &str, extra: serde_json::Value) {
    let payload = serde_json::json!({ "server": server, "service": service });
    let mut payload = payload.as_object().cloned().unwrap_or_default();
    if let serde_json::Value::Object(fields) = extra {
        payload.extend(fields);
    }
    let _ = app.emit("service-job", serde_json::Value::Object(payload));
}

/// Installs the shared gateway once, with the email Let's Encrypt should use.
#[tauri::command]
async fn install_gateway(
    app: tauri::State<'_, App>,
    id: String,
    email: String,
) -> Result<(), String> {
    on_host(app, id, move |server| {
        noah_core::services::install_gateway(&server, &email)
    })
    .await
}

/// Asks the server what the hostname resolves to.
#[tauri::command]
async fn verify_domain(
    app: tauri::State<'_, App>,
    id: String,
    host: String,
) -> Result<Option<String>, String> {
    on_host(app, id, move |server| {
        noah_core::services::verify_domain(&server, &host)
    })
    .await
}

#[tauri::command]
fn remove_server(app: tauri::State<App>, id: String) -> Result<(), String> {
    app.store.guard().remove_server(&id).map_err(into_string)
}

fn into_string(err: impl std::fmt::Display) -> String {
    err.to_string()
}

/// Refresh a token that is close to expiry. Silent on failure: the existing
/// grace period covers offline use, and the next daily tick tries again.
fn refresh_license_tick(handle: &tauri::AppHandle) {
    let app = handle.state::<App>();
    let Some(actions) = app.edition.license_actions() else {
        return;
    };
    let token = match app.store.guard().license() {
        Ok(Some(token)) => token,
        _ => return,
    };
    let Ok(verified) = license::verify(&token, license::TRUSTED_KEYS) else {
        return;
    };
    if verified.mid.as_deref() != Some(app.machine.mid.as_str()) {
        return;
    }
    let expires = verified.expires_at.unwrap_or(0);
    if expires > unix_now() + 14 * 86_400 {
        return;
    }
    let refreshed = tauri::async_runtime::block_on(actions.refresh(
        &token,
        &app.machine.mid,
        env!("CARGO_PKG_VERSION"),
    ));
    let Ok(new_token) = refreshed else { return };
    let Ok(verified) = license::verify(&new_token, license::TRUSTED_KEYS) else {
        return;
    };
    if verified.mid.as_deref() == Some(app.machine.mid.as_str()) {
        let _ = app.store.guard().set_license(Some(&new_token));
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run(edition: Box<dyn Edition>) {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init());
    let builder = edition.register_commands(builder);
    builder
        .setup(move |app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let machine = machine::current(&dir);
            edition.on_start(&AppContext {
                app_data_dir: dir.clone(),
                mid: machine.mid.clone(),
                weak_machine: machine.weak,
                app_version: env!("CARGO_PKG_VERSION").to_string(),
            });
            let store = Store::open(&dir.join("noah.db"))?;
            app.manage(App {
                store: Mutex::new(store),
                data_dir: dir.clone(),
                edition,
                machine,
                streams: Mutex::new(std::collections::HashMap::new()),
                next_stream: std::sync::atomic::AtomicU64::new(1),
            });
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                loop {
                    sample_stacks(&handle.state::<App>());
                    std::thread::sleep(std::time::Duration::from_secs(60));
                }
            });
            let hooks_handle = app.handle().clone();
            std::thread::spawn(move || {
                loop {
                    run_hooks(&hooks_handle);
                    std::thread::sleep(std::time::Duration::from_secs(30));
                }
            });
            let refresh_handle = app.handle().clone();
            std::thread::spawn(move || {
                loop {
                    refresh_license_tick(&refresh_handle);
                    std::thread::sleep(std::time::Duration::from_secs(86_400));
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            servers,
            license_state,
            activate_license,
            deactivate_license,
            get_edition,
            get_machine_id,
            edition_invoke,
            host_key,
            trust_host_key,
            add_server,
            update_server,
            probe_server,
            scan_services,
            create_service,
            check_compose,
            write_compose,
            write_env,
            write_files,
            allow_port,
            server_metrics,
            service_metrics,
            deploy_service,
            save_source,
            service_room,
            install_hooks,
            github_status,
            github_connect,
            github_disconnect,
            github_refresh,
            github_repos,
            github_branches,
            enable_github_deploy,
            restart_service,
            stop_service,
            start_service,
            deployments,
            service_logs,
            start_logs,
            stop_logs,
            save_domains,
            remove_service,
            remove_containers,
            list_images,
            remove_images,
            pull_image,
            install_gateway,
            verify_domain,
            remove_server
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::Locked;
    use std::sync::Mutex;

    #[test]
    fn a_poisoned_lock_is_taken_back_instead_of_panicking() {
        let mutex = Mutex::new(7);
        let _ = std::panic::catch_unwind(|| {
            let _guard = mutex.lock().unwrap();
            panic!("a command panicked while holding the store");
        });
        assert!(mutex.lock().is_err(), "the lock should be poisoned");
        assert_eq!(*mutex.guard(), 7);
    }
}
