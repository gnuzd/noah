use crate::services::{PRELUDE, ROOT};
use crate::store::Server;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

/// What makes a service instead of a hand-written compose file: a repository
/// Noah clones, and for an application how to build and run one branch of it.
/// Written to `/opt/noah/<service>/source.json`, where a later scan reads it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// `compose-git` or `app`
    pub kind: String,
    /// Display name shown in the app; empty falls back to the service slug.
    #[serde(default)]
    pub name: String,
    pub repo: String,
    #[serde(default = "main_branch")]
    pub branch: String,
    /// compose-git: path in the repo; empty means compose.yml
    #[serde(default)]
    pub compose: String,
    /// app: `auto`, `static`, `node` or `dockerfile`
    #[serde(default = "auto_build")]
    pub build: String,
    #[serde(default = "default_dockerfile")]
    pub dockerfile: String,
    #[serde(default)]
    pub build_cmd: String,
    #[serde(default)]
    pub start_cmd: String,
    #[serde(default = "dist")]
    pub output_dir: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "yes")]
    pub auto_deploy: bool,
    #[serde(default)]
    pub previews: bool,
}

fn main_branch() -> String {
    "main".into()
}
fn auto_build() -> String {
    "auto".into()
}
fn default_dockerfile() -> String {
    "Dockerfile".into()
}
fn dist() -> String {
    "dist".into()
}
fn default_port() -> u16 {
    3000
}
fn yes() -> bool {
    true
}

impl Source {
    fn validate(&self) -> Result<()> {
        if self.kind != "compose-git" && self.kind != "app" {
            bail!("unknown source kind");
        }
        if self.kind == "app"
            && !matches!(
                self.build.as_str(),
                "auto" | "static" | "node" | "dockerfile"
            )
        {
            bail!("unknown build mode");
        }
        if self.name.len() > 80 || self.name.chars().any(|c| c.is_control()) {
            bail!("name must be 80 characters or fewer without control characters");
        }
        valid_repo(&self.repo)?;
        valid_branch(&self.branch)?;
        if self.port == 0 {
            bail!("port must be between 1 and 65535");
        }
        if self.kind == "app" && self.build == "node" && self.start_cmd.trim().is_empty() {
            bail!("SSR needs a start command, e.g. `npm run start`");
        }
        Ok(())
    }
}

pub fn valid_repo(repo: &str) -> Result<()> {
    let repo = repo.trim();
    if repo.is_empty()
        || repo.len() > 300
        || repo.starts_with('-')
        || repo.contains("..")
        || !repo.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '/' | ':' | '.' | '_' | '-' | '@' | '+')
        })
    {
        bail!("`{repo}` is not a git repository URL");
    }
    Ok(())
}

pub fn valid_branch(branch: &str) -> Result<()> {
    if branch.is_empty()
        || branch.len() > 120
        || branch.starts_with('-')
        || branch.contains("..")
        || branch.contains("@{")
        || branch.ends_with('/')
        || !branch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-'))
    {
        bail!("`{branch}` is not a branch name");
    }
    Ok(())
}

pub fn valid_service(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn path(service: &str) -> Result<String> {
    if !valid_service(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    if service == "gateway" {
        bail!("the gateway is installed by the app and cannot be created here");
    }
    Ok(format!("{ROOT}/{service}"))
}

/// The generated Dockerfile for an application in its chosen build mode.
fn dockerfile(source: &Source) -> Result<String> {
    if source.build == "dockerfile" {
        return Ok(String::new());
    }
    valid_branch(&source.branch)?;
    let build = if source.build_cmd.trim().is_empty() {
        "npm run build"
    } else {
        source.build_cmd.trim()
    };
    let node = format!("FROM node:22-alpine AS build\nWORKDIR /app\nCOPY . .\nRUN npm ci --no-audit --no-fund || npm install --no-audit --no-fund\nRUN {build}\n");
    // Build and start commands come from the user; newlines would let them add
    // Dockerfile instructions, so only one line is accepted.
    for cmd in [build, source.start_cmd.trim()] {
        if cmd.contains(['\n', '\r']) {
            bail!("build and start commands must be a single line");
        }
    }
    let out = match source.build.as_str() {
        "static" | "auto" => {
            let dir = source.output_dir.trim().trim_start_matches('/');
            if dir.is_empty()
                || dir.contains("..")
                || !dir
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '.' | '-'))
            {
                bail!("output directory must be a relative path inside the repo");
            }
            format!(
                "{node}FROM nginx:1.27-alpine\nCOPY --from=build /app/{dir} /usr/share/nginx/html\nEXPOSE 80\n"
            )
        }
        "node" => format!(
            "{node}FROM node:22-alpine\nWORKDIR /app\nENV NODE_ENV=production\nCOPY --from=build /app /app\nEXPOSE {port}\nCMD [\"sh\", \"-c\", {cmd:?}]\n",
            port = source.port,
            cmd = source.start_cmd.trim()
        ),
        _ => bail!("unknown build mode"),
    };
    Ok(out)
}

/// Compose file Noah writes for an application. The build happens in the
/// cloned branch; the commit is the tag, so every deploy is traceable.
fn app_compose(service: &str, source: &Source) -> String {
    let dockerfile = if source.build == "dockerfile" {
        let file = source.dockerfile.trim().trim_start_matches('/');
        if file.is_empty() {
            "Dockerfile".to_string()
        } else {
            file.to_string()
        }
    } else {
        ".noah.Dockerfile".to_string()
    };
    let port = source.port;
    format!(
        "services:\n  app:\n    build:\n      context: ./src\n      dockerfile: {dockerfile}\n    image: noah/{service}:{branch}\n    restart: unless-stopped\n    expose:\n      - \"{port}\"\n    mem_limit: 512m\n    networks:\n      - noah\nnetworks:\n  noah:\n    external: true\n",
        branch = source.branch.replace('/', "-")
    )
}

/// Git sync + credential helper. The token is written 0600 into the service
/// directory and used through GIT_ASKPASS, never inside the remote URL, so it
/// cannot leak through `.git/config` or `ps`.
pub fn sync_script(
    dir: &str,
    source: &Source,
    token: Option<&str>,
    copy_askpass_from: Option<&str>,
) -> String {
    let repo = clone_url(&source.repo);
    let branch = source.branch.trim();
    let mut script = String::new();
    if let Some(from) = copy_askpass_from {
        script.push_str(&format!(
            "umask 077\nif [ -r '{from}/.noah-askpass.sh' ]; then cp '{from}/.noah-askpass.sh' '{dir}/.noah-askpass.sh' && chmod 700 '{dir}/.noah-askpass.sh'; fi\n"
        ));
    }
    if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
        if token.contains(['\n', '\r', '\0', '\'']) {
            return "echo 'invalid token' >&2; exit 9\n".into();
        }
        script.push_str(&askpass_script(dir, token));
    }
    if source.kind == "compose-git" {
        // The repository owns the service directory, so relative paths in its
        // compose file (build contexts, env_file, volumes) resolve from `dir`.
        // App-managed files are restored after checkout so a repo that happens
        // to track one of those names cannot replace them.
        script.push_str(&format!(
            "git config --global --add safe.directory '{dir}' 2>/dev/null || true\n"
        ));
        script.push_str(&format!(
            "if [ -d '{dir}/.git' ]; then\n  cd '{dir}'\n  git remote set-url origin '{repo}' 2>/dev/null || git remote add origin '{repo}'\n  git fetch --depth 1 origin '{branch}'\nelse\n  rm -rf '{dir}/src'\n  mkdir -p '{dir}'\n  cd '{dir}'\n  git init -q\n  git remote add origin '{repo}'\n  git fetch --depth 1 origin '{branch}'\nfi\n"
        ));
        script.push_str(&format!(
            "rm -rf '{dir}/.noah-keep'\nmkdir -p '{dir}/.noah-keep'\nfor f in .env name database pgdog.toml users.toml domains compose.override.yml source.json .noah-askpass.sh; do\n  if [ -e \"$f\" ]; then cp -a \"$f\" '{dir}/.noah-keep/'; fi\ndone\ngit checkout -f -B '{branch}' 'origin/{branch}'\ngit reset --hard 'origin/{branch}'\nfor f in .env name database pgdog.toml users.toml domains compose.override.yml source.json .noah-askpass.sh; do\n  if [ -e '{dir}/.noah-keep/'\"$f\" ]; then mv -f '{dir}/.noah-keep/'\"$f\" \"$f\"; fi\ndone\nrm -rf '{dir}/.noah-keep'\n"
        ));
    } else {
        script.push_str(&format!(
            "git config --global --add safe.directory '{dir}/src' 2>/dev/null || true\n"
        ));
        script.push_str(&format!(
            "if [ -d '{dir}/src/.git' ]; then\n  cd '{dir}/src'\n  git remote set-url origin '{repo}'\n  git fetch --depth 1 origin '{branch}'\n  git checkout -B '{branch}' 'origin/{branch}'\n  git reset --hard 'origin/{branch}'\nelse\n  rm -rf '{dir}/src'\n  git clone --depth 1 --branch '{branch}' '{repo}' '{dir}/src'\nfi\n"
        ));
    }
    script
}

/// Copies a compose-git repository's compose file to the canonical
/// `compose.yml` Noah runs, now that the repository is checked out at `dir`.
fn compose_copy_script(dir: &str, source: &Source) -> Result<String> {
    let file = if source.compose.trim().is_empty() {
        "compose.yml".to_string()
    } else {
        source.compose.trim().to_string()
    };
    if file.contains("..") || file.starts_with('/') || file.contains(['\'', '\n', '\r']) {
        bail!("compose file must be a path inside the repository");
    }
    Ok(if file == "compose.yml" {
        format!(
            "if [ -r '{dir}/{file}' ]; then chmod 600 '{dir}/compose.yml'; else echo 'compose file {file} is not in the repository' >&2; exit 10; fi\n"
        )
    } else {
        format!(
            "if [ -r '{dir}/{file}' ]; then cp '{dir}/{file}' '{dir}/compose.yml'; chmod 600 '{dir}/compose.yml'; else echo 'compose file {file} is not in the repository' >&2; exit 10; fi\n"
        )
    })
}

/// GitHub slugs picked from the app's repo list are stored as `owner/name`;
/// git needs the full HTTPS URL to clone a private repository.
fn clone_url(repo: &str) -> String {
    let repo = repo.trim();
    if !repo.contains("://") && !repo.contains('@') && !repo.contains(':') {
        if let Some((owner, name)) = github_repo(repo) {
            return format!("https://github.com/{owner}/{name}.git");
        }
    }
    repo.to_string()
}

/// Shell snippet that writes the GIT_ASKPASS helper for a repository token.
fn askpass_script(dir: &str, token: &str) -> String {
    let path = format!("{dir}/.noah-askpass.sh");
    format!(
        "umask 077\ncat > '{path}' <<'NOAH_ASKPASS'\n#!/bin/sh\ncase \"$1\" in\n  Username*) echo x-access-token ;;\n  *) printf '%s\\n' '{token}' ;;\nesac\nNOAH_ASKPASS\nchmod 700 '{path}'\nexport GIT_ASKPASS='{path}'\nexport GIT_TERMINAL_PROMPT=0\n"
    )
}

/// Refreshes the stored askpass helper with a fresh token, for short-lived
/// GitHub App installation tokens.
pub fn token_script(service: &str, token: &str) -> Result<String> {
    let dir = path(service)?;
    if token.trim().is_empty() || token.contains(['\n', '\r', '\0', '\'']) {
        bail!("invalid GitHub token");
    }
    Ok(askpass_script(&dir, token))
}

/// Runs `token_script` on the server.
pub fn refresh_token(server: &Server, service: &str, token: &str) -> Result<()> {
    let script = token_script(service, token)?;
    let out = crate::ssh::run_with_timeout(server, &script, crate::ssh::LONG_TIMEOUT)?;
    if !out.ok() {
        bail!("refreshing GitHub token: {}", out.stderr.trim());
    }
    Ok(())
}

/// Writes the source marker, clones or updates the branch, and renders the
/// service's compose/Dockerfile. What gets built is `deploy_script`'s job.
pub fn save_source(
    server: &Server,
    service: &str,
    source: &Source,
    token: Option<&str>,
) -> Result<()> {
    save_source_with(server, service, source, token, None)
}

fn save_source_with(
    server: &Server,
    service: &str,
    source: &Source,
    token: Option<&str>,
    copy_askpass_from: Option<&str>,
) -> Result<()> {
    source.validate()?;
    let dir = path(service)?;
    let marker = serde_json::to_string_pretty(source)?;
    let mut script = format!("{PRELUDE}mkdir -p '{dir}'\ncd '{dir}'\n");
    crate::services::heredoc_pub(&mut script, &format!("{dir}/source.json"), &marker);
    script.push_str(&format!("chmod 600 '{dir}/source.json'\n"));
    script.push_str(&sync_script(&dir, source, token, copy_askpass_from));
    if source.kind == "compose-git" {
        script.push_str(&compose_copy_script(&dir, source)?);
    } else {
        let dockerfile = dockerfile(source)?;
        if !dockerfile.is_empty() {
            crate::services::heredoc_pub(
                &mut script,
                &format!("{dir}/src/.noah.Dockerfile"),
                &dockerfile,
            );
        }
        crate::services::heredoc_pub(
            &mut script,
            &format!("{dir}/compose.yml"),
            &app_compose(service, source),
        );
        script.push_str(&format!("chmod 600 '{dir}/compose.yml'\n"));
    }
    let out = crate::ssh::run_with_timeout(server, &script, crate::ssh::LONG_TIMEOUT)?;
    if !out.ok() {
        bail!("saving source: {}", out.stderr.trim());
    }
    Ok(())
}

/// Prefix a deploy script with the git sync (and credential helper when one was
/// saved earlier). `--build` is added by the caller through the returned flag.
pub fn prepare_script(service: &str, source: &Source) -> Result<String> {
    let dir = path(service)?;
    let mut script = String::new();
    script.push_str("if [ -x '.noah-askpass.sh' ]; then export GIT_ASKPASS=\"$PWD/.noah-askpass.sh\" GIT_TERMINAL_PROMPT=0; fi\n");
    script.push_str(&sync_script(&dir, source, None, None));
    if source.kind == "compose-git" {
        script.push_str(&compose_copy_script(&dir, source)?);
    } else {
        let dockerfile = dockerfile(source)?;
        if !dockerfile.is_empty() {
            crate::services::heredoc_pub(
                &mut script,
                &format!("{dir}/src/.noah.Dockerfile"),
                &dockerfile,
            );
        }
    }
    Ok(script)
}

/// The source marker the scan reads back. Absent means a plain compose stack.
pub fn parse_source(text: &str) -> Option<Source> {
    let source: Source = serde_json::from_str(text).ok()?;
    source.validate().ok()?;
    Some(source)
}

/// Reads the source marker of a service on the server.
pub fn read_source(server: &Server, service: &str) -> Result<Option<Source>> {
    let dir = path(service)?;
    let file = format!("{dir}/source.json");
    let script = format!("[ -r '{file}' ] && cat '{file}' || true\n");
    let out = crate::ssh::run(server, &script)?;
    if !out.ok() {
        bail!("reading source: {}", out.stderr.trim());
    }
    Ok(parse_source(&out.stdout))
}

/// Creates or updates the preview service of a branch, cloned from the main
/// service's credentials. The main service is not touched.
pub fn save_preview(server: &Server, service: &str, branch: &str) -> Result<String> {
    let dir = path(service)?;
    let Some(mut source) = read_source(server, service)? else {
        bail!("{service} is not built from a repository");
    };
    if !source.previews {
        bail!("previews are off for {service}");
    }
    valid_branch(branch)?;
    if branch == source.branch {
        bail!("`{branch}` is the main branch; deploy {service} instead");
    }
    let name = preview_name(service, branch)
        .ok_or_else(|| anyhow::anyhow!("branch name is too long for a preview"))?;
    let count_script = format!(
        "ls -d {ROOT}/{service}-* 2>/dev/null | while read -r d; do [ -f \"$d/source.json\" ] && echo \"$d\"; done\n"
    );
    let out = crate::ssh::run(server, &count_script)?;
    let existing: Vec<String> = out
        .stdout
        .lines()
        .filter_map(|p| p.rsplit('/').next().map(str::to_string))
        .filter(|n| n != service && n.starts_with(&format!("{service}-")) && valid_service(n))
        .collect();
    // One preview at a time: a newer pull request replaces the slot only after
    // the current preview is removed.
    if !existing.contains(&name) && !existing.is_empty() {
        bail!("only one preview per service; remove the current preview first");
    }
    source.branch = branch.to_string();
    source.previews = false;
    save_source_with(server, &name, &source, None, Some(&dir))?;
    Ok(name)
}

/// Branch name turned into a service-name suffix: `feature/login` becomes
/// `feature-login`. Empty or too long branches cannot become a preview.
pub fn preview_name(service: &str, branch: &str) -> Option<String> {
    let slug: String = branch
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() || slug.len() > 30 {
        return None;
    }
    let name = format!("{service}-{slug}");
    valid_service(&name).then_some(name)
}

/// The path of the receiver's queue for one service.
pub const HOOKS_DIR: &str = "/opt/noah/.hooks";

/// Receiver container behind the gateway. It validates GitHub's HMAC and
/// queues the pushed branch; the app's tick does the deploy.
pub fn hook_script(hook_host: &str) -> Result<String> {
    if !crate::services::valid_host_pub(hook_host) {
        bail!("`{hook_host}` is not a hostname");
    }
    let pf = format!("{HOOKS_DIR}/compose.yml");
    let py = format!("{HOOKS_DIR}/receiver.py");
    let compose = format!(
        "services:\n  hooks:\n    image: python:3.12-alpine\n    restart: unless-stopped\n    command: [\"python\", \"/data/receiver.py\"]\n    volumes:\n      - /opt/noah/.hooks:/data\n    mem_limit: 128m\n    networks:\n      - noah\n    labels:\n      traefik.enable: \"true\"\n      traefik.http.routers.noah-hooks.rule: \"Host(`{hook_host}`)\"\n      traefik.http.routers.noah-hooks.entrypoints: websecure\n      traefik.http.routers.noah-hooks.tls.certresolver: le\n      traefik.http.services.noah-hooks.loadbalancer.server.port: \"8000\"\n    healthcheck:\n      test: [\"CMD\", \"python\", \"-c\", \"import urllib.request;urllib.request.urlopen('http://127.0.0.1:8000/health')\"]\n      interval: 30s\nnetworks:\n  noah:\n    external: true\n"
    );
    let receiver = r#"import hashlib, hmac, http.server, json, os, pathlib, urllib.parse
ROOT = pathlib.Path("/data")
class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args): pass
    def do_GET(self):
        if self.path == "/health":
            self.send_response(200); self.end_headers(); self.wfile.write(b"ok")
        else:
            self.send_response(404); self.end_headers()
    def do_POST(self):
        parts = urllib.parse.urlparse(self.path).path.strip("/").split("/")
        if len(parts) != 2 or parts[0] != "hook" or not parts[1].replace("-", "").isalnum():
            self.send_response(404); self.end_headers(); return
        service = parts[1]
        secret_file = ROOT / f"{service}.secret"
        if not secret_file.exists():
            self.send_response(404); self.end_headers(); return
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        secret = secret_file.read_bytes().strip()
        expected = "sha256=" + hmac.new(secret, body, hashlib.sha256).hexdigest()
        if not hmac.compare_digest(expected, self.headers.get("X-Hub-Signature-256", "")):
            self.send_response(403); self.end_headers(); return
        try:
            event = self.headers.get("X-GitHub-Event", "")
            payload = json.loads(body)
            line = ""
            if event in ("push", "create"):
                ref = payload.get("ref", "")
                if isinstance(ref, str) and ref.startswith("refs/heads/"):
                    branch = ref[len("refs/heads/"):]
                    if branch and "\n" not in branch and "\t" not in branch and len(branch) < 200:
                        line = "push\t" + branch
            elif event == "pull_request":
                if payload.get("action") in ("opened", "synchronize", "reopened"):
                    pr = payload.get("pull_request") or {}
                    head = (pr.get("head") or {}).get("ref", "")
                    base = (pr.get("base") or {}).get("ref", "")
                    if isinstance(head, str) and isinstance(base, str) and head and base and len(head) < 200 and len(base) < 200:
                        if "\n" not in head and "\t" not in head and "\n" not in base and "\t" not in base:
                            line = "pr\t" + head + "\t" + base
            if line:
                with open(ROOT / f"{service}.queue", "a") as f:
                    f.write(line + "\n")
            self.send_response(202); self.end_headers(); self.wfile.write(b"queued")
        except Exception:
            self.send_response(400); self.end_headers()
http.server.ThreadingHTTPServer(("0.0.0.0", 8000), Handler).serve_forever()
"#;
    let mut script = format!("{PRELUDE}mkdir -p '{HOOKS_DIR}'\ncd '{HOOKS_DIR}'\n");
    crate::services::heredoc_pub(&mut script, &pf, &compose);
    crate::services::heredoc_pub(&mut script, &py, receiver);
    script.push_str(&format!(
        "chmod 600 '{pf}'\nchmod 755 '{py}'\ndocker network inspect noah >/dev/null 2>&1 || docker network create noah >/dev/null\ndocker compose up -d --remove-orphans\n"
    ));
    Ok(script)
}

pub fn install_hooks(server: &Server, hook_host: &str) -> Result<()> {
    let script = hook_script(hook_host)?;
    let out = crate::ssh::run_with_timeout(server, &script, crate::ssh::LONG_TIMEOUT)?;
    if !out.ok() {
        bail!("installing webhook receiver: {}", out.stderr.trim());
    }
    Ok(())
}

/// Writes the shared secret for one service's GitHub webhook.
pub fn set_hook_secret(server: &Server, service: &str, secret: &str) -> Result<()> {
    path(service)?;
    if secret.trim().is_empty() || secret.contains(['\n', '\r', '\0']) {
        bail!("webhook secret cannot be empty or span lines");
    }
    let file = format!("{HOOKS_DIR}/{service}.secret");
    let mut script = format!("{PRELUDE}mkdir -p '{HOOKS_DIR}'\n");
    crate::services::heredoc_pub(&mut script, &file, secret.trim());
    script.push_str(&format!("chmod 600 '{file}'\n"));
    let out = crate::ssh::run(server, &script)?;
    if !out.ok() {
        bail!("saving webhook secret: {}", out.stderr.trim());
    }
    Ok(())
}

/// One trigger queued by the webhook receiver.
#[derive(Debug, Clone, PartialEq)]
pub struct QueuedHook {
    pub service: String,
    pub branch: String,
    /// pull request base branch; `None` for a push
    pub base: Option<String>,
}

/// Branches queued by the webhook receiver since the last tick, keyed by
/// service. The queue is cleared only after it is read: a failed deploy is
/// reported by the deploy itself rather than replaying the webhook forever.
pub fn take_queued_branches(server: &Server) -> Result<Vec<QueuedHook>> {
    let script = format!(
        "cd '{HOOKS_DIR}' 2>/dev/null || exit 0\nfor f in *.queue; do [ -f \"$f\" ] || continue\n s=${{f%.queue}}\n while IFS= read -r b; do [ -n \"$b\" ] && printf '%s\\t%s\\n' \"$s\" \"$b\"; done < \"$f\"\n rm -f \"$f\"\ndone\n"
    );
    let out = crate::ssh::run(server, &script)?;
    if !out.ok() {
        bail!("reading webhook queue: {}", out.stderr.trim());
    }
    Ok(parse_queued(&out.stdout))
}

fn parse_queued(stdout: &str) -> Vec<QueuedHook> {
    stdout
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let service = parts.next()?;
            if !valid_service(service) {
                return None;
            }
            let (branch, base) = match parts.next()? {
                "push" => (parts.next()?, None),
                "pr" => (parts.next()?, Some(parts.next()?.to_string())),
                // Queue lines written before pull requests were added.
                branch => (branch, None),
            };
            if valid_branch(branch).is_err() {
                return None;
            }
            if let Some(base) = &base {
                if valid_branch(base).is_err() {
                    return None;
                }
            }
            Some(QueuedHook {
                service: service.to_string(),
                branch: branch.to_string(),
                base,
            })
        })
        .collect()
}

/// Owner and repository of a GitHub URL, for creating the webhook.
pub fn github_repo(repo: &str) -> Option<(String, String)> {
    let repo = repo.trim().trim_end_matches('/').trim_end_matches(".git");
    let path = if repo.matches('/').count() == 1 && !repo.contains(':') {
        repo
    } else {
        repo.rsplit_once("github.com")
            .map(|(_, rest)| rest.trim_start_matches([':', '/']))?
    };
    let (owner, name) = path.split_once('/')?;
    if owner.is_empty()
        || name.is_empty()
        || !owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return None;
    }
    Some((owner.to_string(), name.to_string()))
}

/// Creates or updates the repository webhook using an installation token (or
/// a personal token). The token is never placed in argv or stored on the host.
pub fn connect_github(
    server: &Server,
    service: &str,
    source: &Source,
    hook_host: &str,
    secret: &str,
    token: &str,
) -> Result<String> {
    path(service)?;
    crate::services::valid_host_pub(hook_host)
        .then_some(())
        .ok_or_else(|| anyhow::anyhow!("`{hook_host}` is not a hostname"))?;
    if secret.trim().is_empty() || secret.contains(['\n', '\r', '"']) {
        bail!("webhook secret cannot be empty or contain quotes or newlines");
    }
    if token.trim().is_empty() || token.contains(['\n', '\r']) {
        bail!("GitHub token cannot be empty or span lines");
    }
    set_hook_secret(server, service, secret)?;
    let url = format!("https://{hook_host}/hook/{service}");
    let id = crate::github::save_repo_webhook(token.trim(), &source.repo, &url, secret.trim())?;
    Ok(id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> Source {
        Source {
            kind: "app".into(),
            name: String::new(),
            repo: "https://github.com/acme/web".into(),
            branch: "main".into(),
            compose: String::new(),
            build: "auto".into(),
            dockerfile: "Dockerfile".into(),
            build_cmd: String::new(),
            start_cmd: String::new(),
            output_dir: "dist".into(),
            port: 3000,
            auto_deploy: true,
            previews: false,
        }
    }

    fn shell_ok(script: &str) {
        let mut child = std::process::Command::new("sh")
            .arg("-n")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        assert!(child.wait().unwrap().success(), "shell syntax: {script}");
    }

    #[test]
    fn validates_repos_branches_and_services() {
        assert!(valid_repo("git@github.com:acme/web.git").is_ok());
        assert!(valid_repo("https://github.com/acme/web.git").is_ok());
        assert!(valid_repo("https://x/';rm -rf /").is_err());
        assert!(valid_branch("feature/login").is_ok());
        assert!(valid_branch("--upload-pack=x").is_err());
        assert!(valid_branch("a b").is_err());
        assert!(valid_repo("https://github.com/acme/web.git").is_ok());
    }

    #[test]
    fn accepts_a_display_name_and_round_trips_it() {
        let mut s = app();
        s.name = "Noah Server".into();
        assert!(s.validate().is_ok());
        let marker = serde_json::to_string(&s).unwrap();
        assert!(marker.contains("\"name\":\"Noah Server\""));
        let parsed: Source = serde_json::from_str(&marker).unwrap();
        assert_eq!(parsed.name, "Noah Server");
        s.name = "bad\nname".into();
        assert!(s.validate().is_err());
    }

    #[test]
    fn renders_three_app_modes() {
        let mut s = app();
        assert!(dockerfile(&s).unwrap().contains("nginx:1.27-alpine"));
        s.build = "node".into();
        s.start_cmd = "npm run start".into();
        let d = dockerfile(&s).unwrap();
        assert!(d.contains("EXPOSE 3000") && d.contains("npm run start"));
        s.build = "dockerfile".into();
        assert!(dockerfile(&s).unwrap().is_empty());
        assert!(app_compose("web", &s).contains("dockerfile: Dockerfile"));
    }

    #[test]
    fn rejects_shell_injection() {
        let mut s = app();
        s.build = "static".into();
        s.output_dir = "../etc".into();
        assert!(dockerfile(&s).is_err());
        s.output_dir = "dist".into();
        s.start_cmd = "x\nRUN evil".into();
        s.build = "node".into();
        assert!(dockerfile(&s).is_err());
        s.start_cmd = String::new();
        assert!(s.validate().is_err());
    }

    #[test]
    fn generated_scripts_parse() {
        let s = app();
        let script = sync_script("/opt/noah/web", &s, Some("ghp_secret"), None);
        shell_ok(&format!("{PRELUDE}{script}"));
        assert!(!script.contains("https://x-access-token"));
        assert!(script.contains("GIT_ASKPASS"));
        let mut full = String::new();
        crate::services::heredoc_pub(&mut full, "/opt/noah/web/source.json", "{}");
        crate::services::heredoc_pub(
            &mut full,
            "/opt/noah/web/compose.yml",
            &app_compose("web", &s),
        );
        shell_ok(&format!("set -e\n{full}"));
        let hooks = hook_script("hooks.example.com").unwrap();
        shell_ok(&hooks.replace("python -c", "true"));
        shell_ok("cd /opt/noah/.hooks\nfor f in *.queue; do s=dummy; done\n");
    }

    #[test]
    fn compose_git_checks_out_at_the_service_directory() {
        let mut s = app();
        s.kind = "compose-git".into();
        s.compose = "docker-compose.yml".into();
        let sync = sync_script("/opt/noah/web", &s, None, None);
        shell_ok(&format!("{PRELUDE}{sync}"));
        assert!(sync.contains("git init -q"));
        assert!(sync.contains("mkdir -p '/opt/noah/web'\n  cd '/opt/noah/web'"));
        assert!(!sync.contains("cd '/opt/noah/web/src'"));
        assert!(sync.contains("rm -rf '/opt/noah/web/src'"));
        let copy = compose_copy_script("/opt/noah/web", &s).unwrap();
        assert!(copy.contains("cp '/opt/noah/web/docker-compose.yml' '/opt/noah/web/compose.yml'"));
        s.compose = "compose.yml".into();
        let same = compose_copy_script("/opt/noah/web", &s).unwrap();
        assert!(!same.contains("cp "));
    }

    #[test]
    fn reads_github_repos() {
        assert_eq!(
            github_repo("https://github.com/acme/web.git"),
            Some(("acme".into(), "web".into()))
        );
        assert_eq!(github_repo("acme/web"), Some(("acme".into(), "web".into())));
        assert_eq!(clone_url("acme/web"), "https://github.com/acme/web.git");
        assert_eq!(
            clone_url("https://github.com/acme/web.git"),
            "https://github.com/acme/web.git"
        );
        assert_eq!(
            github_repo("git@github.com:acme/web-ui.git"),
            Some(("acme".into(), "web-ui".into()))
        );
        assert!(github_repo("https://gitlab.com/acme/web.git").is_none());
        assert!(github_repo("https://github.com/acme").is_none());
    }

    #[test]
    fn preview_names_are_slugs() {
        assert_eq!(
            preview_name("web", "feature/Login").as_deref(),
            Some("web-feature-login")
        );
        assert_eq!(preview_name("web", "main"), Some("web-main".into()));
        assert!(preview_name("web", "///").is_none());
    }

    #[test]
    fn queues_pushes_and_pull_requests() {
        let queued = parse_queued("web\tpush\tmain\nweb\tpr\tfeature/login\tmain\nbad name\tpush\tmain\nweb\tpush\t--bad\n");
        assert_eq!(
            queued,
            vec![
                QueuedHook {
                    service: "web".into(),
                    branch: "main".into(),
                    base: None,
                },
                QueuedHook {
                    service: "web".into(),
                    branch: "feature/login".into(),
                    base: Some("main".into()),
                },
            ]
        );
    }

    #[test]
    fn parses_only_valid_markers() {
        let s = app();
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(parse_source(&text), Some(s));
        assert!(parse_source("{}").is_none());
        assert!(parse_source("not json").is_none());
    }
}
