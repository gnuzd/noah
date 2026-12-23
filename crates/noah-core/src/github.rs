//! GitHub App connection: manifest flow, installation, tokens and repo access.
//! Credentials live in the app data dir (0600) and never leave the machine
//! except as a short-lived JWT or installation token.
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GithubAuth {
    pub app_id: u64,
    pub slug: String,
    pub client_id: String,
    pub client_secret: String,
    pub pem: String,
    pub webhook_secret: String,
    pub html_url: String,
    #[serde(default)]
    pub installation_id: Option<u64>,
    #[serde(default)]
    pub account: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GithubStatus {
    pub connected: bool,
    pub installed: bool,
    pub slug: Option<String>,
    pub account: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubRepo {
    pub full_name: String,
    pub default_branch: String,
    pub private: bool,
    pub clone_url: String,
}

pub fn status(path: &Path) -> Result<GithubStatus> {
    let auth = load(path)?;
    Ok(GithubStatus {
        connected: auth.is_some(),
        installed: auth.as_ref().is_some_and(|a| a.installation_id.is_some()),
        slug: auth.as_ref().map(|a| a.slug.clone()),
        account: auth.and_then(|a| a.account),
    })
}

pub fn load(path: &Path) -> Result<Option<GithubAuth>> {
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&text).ok())
}

pub fn save(path: &Path, auth: &GithubAuth) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_private(path, serde_json::to_string_pretty(auth)?.as_bytes())
}

fn write_private(path: &Path, text: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(text)?;
    Ok(())
}

pub fn generate_secret() -> String {
    random_hex(32)
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    let _ = getrandom::getrandom(&mut buf);
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn jwt(auth: &GithubAuth) -> Result<String> {
    #[derive(Serialize)]
    struct Claims {
        iat: u64,
        exp: u64,
        iss: u64,
    }
    let now = now();
    let header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256);
    let claims = Claims {
        iat: now.saturating_sub(60),
        exp: now + 540,
        iss: auth.app_id,
    };
    let key = jsonwebtoken::EncodingKey::from_rsa_pem(auth.pem.as_bytes())?;
    Ok(jsonwebtoken::encode(&header, &claims, &key)?)
}

/// HTTP through curl so headers and bodies stay in 0600 temp files, never argv.
fn curl(
    method: &str,
    url: &str,
    auth: Option<&str>,
    body: Option<&Value>,
) -> Result<(u16, String)> {
    let tag = format!(
        "{}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        random_hex(4)
    );
    let tmp = std::env::temp_dir();
    let cfg = tmp.join(format!("noah-gh-{tag}.cfg"));
    let out = tmp.join(format!("noah-gh-{tag}.out"));
    let req = tmp.join(format!("noah-gh-{tag}.json"));
    let mut config = String::from("header = \"Accept: application/vnd.github+json\"\nheader = \"X-GitHub-Api-Version: 2022-11-28\"\n");
    if let Some(token) = auth {
        if token.contains(['\n', '\r', '"']) {
            bail!("invalid GitHub credential");
        }
        config.push_str(&format!("header = \"Authorization: Bearer {token}\"\n"));
    }
    write_private(&cfg, config.as_bytes())?;
    if let Some(body) = body {
        write_private(&req, serde_json::to_string(body)?.as_bytes())?;
    }
    let result = (|| -> Result<(u16, String)> {
        use std::process::Command;
        let mut cmd = Command::new("curl");
        cmd.args(["-sS", "-K", cfg.to_str().unwrap_or(""), "-X", method, "-o"])
            .arg(&out)
            .args(["-w", "%{http_code}"]);
        if body.is_some() {
            cmd.arg("--data-binary").arg(format!("@{}", req.display()));
        }
        cmd.arg(url);
        let output = cmd.output()?;
        if !output.status.success() {
            bail!(
                "GitHub request failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        let code = String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<u16>()
            .unwrap_or(0);
        let text = std::fs::read_to_string(&out).unwrap_or_default();
        Ok((code, text))
    })();
    let _ = std::fs::remove_file(&cfg);
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_file(&req);
    result
}

fn api(method: &str, url: &str, auth: Option<&str>, body: Option<&Value>) -> Result<Value> {
    let (code, text) = curl(method, url, auth, body)?;
    if !(200..300).contains(&code) {
        let message = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| {
                v.get("message")
                    .and_then(|m| m.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| text.trim().chars().take(200).collect());
        bail!("GitHub returned {code}: {message}");
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|e| anyhow::anyhow!("GitHub response: {e}"))
}

fn install_url(auth: &GithubAuth) -> String {
    format!("https://github.com/apps/{}/installations/new", auth.slug)
}

fn open_url(url: &str) -> Result<()> {
    let status = {
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open").arg(url).status()?
        }
        #[cfg(target_os = "windows")]
        {
            std::process::Command::new("cmd")
                .args(["/C", "start", "", url])
                .status()?
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            std::process::Command::new("xdg-open").arg(url).status()?
        }
    };
    if !status.success() {
        bail!("could not open the browser");
    }
    Ok(())
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| {
            v.replace("%2F", "/")
                .replace("%2f", "/")
                .replace("%3A", ":")
        })
    })
}

fn manifest(redirect: &str) -> Value {
    json!({
        "name": format!("Noah {}", &random_hex(3)),
        "url": "https://github.com/gnuzd/noah",
        "redirect_url": redirect,
        "public": false,
        "default_permissions": {
            "contents": "read",
            "metadata": "read",
            "pull_requests": "read",
            "repository_hooks": "write"
        },
        "default_events": []
    })
}

fn manifest_form(manifest: &Value, state: &str) -> String {
    let escaped = html_escape(&manifest.to_string());
    let action = format!("https://github.com/settings/apps/new?state={state}");
    format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Noah · GitHub</title><p>Opening GitHub…</p><form id=\"f\" method=\"post\" action=\"{action}\"><input type=\"hidden\" name=\"manifest\" value=\"{escaped}\"></form><script>document.getElementById('f').submit()</script>"
    )
}

fn serve_page(stream: &mut std::net::TcpStream, status: &str, html: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    let _ = stream.write_all(response.as_bytes());
}

/// Runs the manifest flow in a browser, exchanges the one-time code, and waits
/// for the user to install the new app on a repository.
fn create_app(path: &Path) -> Result<GithubAuth> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;
    let state = random_hex(16);
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let manifest = manifest(&redirect);
    let form = manifest_form(&manifest, &state);
    open_url(&format!("http://127.0.0.1:{port}/"))?;
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut buf = [0u8; 8192];
    let code = loop {
        if Instant::now() > deadline {
            bail!("GitHub authorization timed out");
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let target = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                if let Some((_, query)) = target.split_once('?') {
                    if target.starts_with("/callback") {
                        let got_state = query_param(query, "state").unwrap_or_default();
                        let code = query_param(query, "code").unwrap_or_default();
                        if got_state != state || code.is_empty() {
                            serve_page(
                                &mut stream,
                                "400 Bad Request",
                                "<p>Invalid GitHub response. Close this window and try again.</p>",
                            );
                        } else {
                            serve_page(&mut stream, "200 OK", "<p>GitHub connected. You can close this window and return to Noah.</p>");
                            break code;
                        }
                    } else {
                        serve_page(&mut stream, "404 Not Found", "");
                    }
                } else if target == "/" {
                    serve_page(&mut stream, "200 OK", &form);
                } else {
                    serve_page(&mut stream, "404 Not Found", "");
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e.into()),
        }
    };
    if !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        bail!("GitHub returned an invalid authorization code");
    }
    let (status, text) = curl(
        "POST",
        &format!("https://api.github.com/app-manifests/{code}/conversions"),
        None,
        None,
    )?;
    if !(200..300).contains(&status) {
        bail!("GitHub app creation failed ({status}): {}", text.trim());
    }
    let value: Value = serde_json::from_str(&text)?;
    let auth = parse_conversion(&value)?;
    save(path, &auth)?;
    Ok(auth)
}

fn parse_conversion(value: &Value) -> Result<GithubAuth> {
    let field = |name: &str| -> Result<String> {
        value
            .get(name)
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| anyhow::anyhow!("GitHub app response is missing {name}"))
    };
    Ok(GithubAuth {
        app_id: value
            .get("id")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| anyhow::anyhow!("GitHub app response is missing id"))?,
        slug: field("slug")?,
        client_id: field("client_id")?,
        client_secret: field("client_secret")?,
        pem: field("pem")?,
        // Null when the manifest registers no app-level webhook; repo hooks use
        // their own per-service secrets, so a local random value is enough.
        webhook_secret: value
            .get("webhook_secret")
            .and_then(|v| v.as_str())
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .unwrap_or_else(generate_secret),
        html_url: field("html_url")?,
        installation_id: None,
        account: None,
    })
}

fn find_installation(auth: &GithubAuth) -> Result<Option<(u64, Option<String>)>> {
    let token = jwt(auth)?;
    let value = api(
        "GET",
        "https://api.github.com/app/installations?per_page=100",
        Some(&token),
        None,
    )?;
    let Some(first) = value.as_array().and_then(|items| items.first()) else {
        return Ok(None);
    };
    let Some(id) = first.get("id").and_then(|v| v.as_u64()) else {
        return Ok(None);
    };
    let account = first
        .get("account")
        .and_then(|a| a.get("login"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    Ok(Some((id, account)))
}

fn wait_for_installation(auth: &mut GithubAuth, path: &Path, wait: Duration) -> Result<bool> {
    let deadline = Instant::now() + wait;
    loop {
        if let Ok(Some((id, account))) = find_installation(auth) {
            auth.installation_id = Some(id);
            auth.account = account;
            save(path, auth)?;
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Connects GitHub (creating the app if needed), opens the install page, then
/// waits for the installation to show up.
pub fn connect(path: &Path) -> Result<GithubStatus> {
    let mut auth = match load(path)? {
        Some(auth) => auth,
        None => create_app(path)?,
    };
    if auth.installation_id.is_none() {
        open_url(&install_url(&auth))?;
        wait_for_installation(&mut auth, path, Duration::from_secs(120))?;
    }
    status(path)
}

/// Removes the local GitHub connection. Also deletes the app on GitHub when
/// reachable; the local file is removed either way.
pub fn disconnect(path: &Path) -> Result<GithubStatus> {
    if let Some(auth) = load(path)? {
        if let Ok(jwt) = jwt(&auth) {
            let _ = api("DELETE", "https://api.github.com/app", Some(&jwt), None);
        }
    }
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    status(path)
}

/// Checks GitHub for an installation without opening the browser.
pub fn refresh(path: &Path) -> Result<GithubStatus> {
    let mut auth = match load(path)? {
        Some(auth) => auth,
        None => return status(path),
    };
    if auth.installation_id.is_none() {
        if let Some((id, account)) = find_installation(&auth)? {
            auth.installation_id = Some(id);
            auth.account = account;
            save(path, &auth)?;
        }
    }
    status(path)
}

fn ready_auth(path: &Path) -> Result<GithubAuth> {
    let auth = load(path)?.ok_or_else(|| anyhow::anyhow!("Connect GitHub first"))?;
    if auth.installation_id.is_some() {
        return Ok(auth);
    }
    bail!("Install the Noah GitHub app on your account first");
}

fn installation_token(path: &Path) -> Result<String> {
    let auth = ready_auth(path)?;
    let jwt = jwt(&auth)?;
    let value = api(
        "POST",
        &format!(
            "https://api.github.com/app/installations/{}/access_tokens",
            auth.installation_id.unwrap_or_default()
        ),
        Some(&jwt),
        Some(&json!({})),
    )?;
    value
        .get("token")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("GitHub returned no installation token"))
}

/// A short-lived token for cloning private repositories and managing webhooks.
pub fn token(path: &Path) -> Result<String> {
    installation_token(path)
}

pub fn repos(path: &Path) -> Result<Vec<GithubRepo>> {
    let token = installation_token(path)?;
    let value = api(
        "GET",
        "https://api.github.com/installation/repositories?per_page=100",
        Some(&token),
        None,
    )?;
    let list = value
        .get("repositories")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut repos = Vec::new();
    for item in list {
        let Some(full_name) = item.get("full_name").and_then(|v| v.as_str()) else {
            continue;
        };
        repos.push(GithubRepo {
            full_name: full_name.to_string(),
            default_branch: item
                .get("default_branch")
                .and_then(|v| v.as_str())
                .unwrap_or("main")
                .to_string(),
            private: item
                .get("private")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            clone_url: item
                .get("clone_url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        });
    }
    Ok(repos)
}

/// Owner and name of a repository URL or `owner/name` slug.
pub fn repo_slug(repo: &str) -> Option<(String, String)> {
    if let Some(found) = crate::apps::github_repo(repo) {
        return Some(found);
    }
    let (owner, name) = repo.trim().trim_end_matches(".git").split_once('/')?;
    let ok = |text: &str, dots: bool| {
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_') || (dots && c == '.'))
    };
    (ok(owner, false) && ok(name, true)).then(|| (owner.to_string(), name.to_string()))
}

pub fn branches(path: &Path, repo: &str) -> Result<Vec<String>> {
    let (owner, name) =
        repo_slug(repo).ok_or_else(|| anyhow::anyhow!("`{repo}` is not a GitHub repository"))?;
    let token = installation_token(path)?;
    let value = api(
        "GET",
        &format!("https://api.github.com/repos/{owner}/{name}/branches?per_page=100"),
        Some(&token),
        None,
    )?;
    Ok(value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|b| b.get("name").and_then(|v| v.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default())
}

/// Creates (or updates) a repository webhook pointing at this server's
/// receiver. Matched by URL so repeated deploys never stack duplicate hooks.
pub fn save_repo_webhook(token: &str, repo: &str, url: &str, secret: &str) -> Result<u64> {
    let (owner, name) =
        repo_slug(repo).ok_or_else(|| anyhow::anyhow!("`{repo}` is not a GitHub repository"))?;
    let base = format!("https://api.github.com/repos/{owner}/{name}/hooks");
    let hooks = api("GET", &format!("{base}?per_page=100"), Some(token), None)?;
    let existing = hooks.as_array().and_then(|items| {
        items
            .iter()
            .find(|h| h.pointer("/config/url").and_then(|v| v.as_str()) == Some(url))
            .and_then(|h| h.get("id").and_then(|v| v.as_u64()))
    });
    let body = json!({
        "name": "web",
        "active": true,
        "events": ["push", "pull_request"],
        "config": {
            "url": url,
            "content_type": "json",
            "secret": secret,
            "insecure_ssl": "0"
        }
    });
    let value = match existing {
        Some(id) => api("PATCH", &format!("{base}/{id}"), Some(token), Some(&body))?,
        None => api("POST", &base, Some(token), Some(&body))?,
    };
    value
        .get("id")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| anyhow::anyhow!("GitHub returned no webhook id"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsonwebtoken_crypto_provider_is_available() {
        let header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256);
        let key = jsonwebtoken::EncodingKey::from_secret(b"test-secret");
        let token = jsonwebtoken::encode(&header, &json!({ "sub": "test" }), &key).unwrap();
        assert!(!token.is_empty());
    }

    #[test]
    fn manifest_requests_only_what_is_needed() {
        let m = manifest("http://127.0.0.1:1234/callback");
        assert_eq!(m["redirect_url"], "http://127.0.0.1:1234/callback");
        assert_eq!(m["default_permissions"]["contents"], "read");
        assert_eq!(m["default_permissions"]["repository_hooks"], "write");
        assert_eq!(m["default_permissions"]["pull_requests"], "read");
        assert!(m["public"] == false);
    }

    #[test]
    fn status_is_disconnected_without_a_file() {
        let path = std::env::temp_dir().join(format!("noah-gh-missing-{}.json", random_hex(4)));
        assert_eq!(
            status(&path).unwrap(),
            GithubStatus {
                connected: false,
                installed: false,
                slug: None,
                account: None
            }
        );
    }

    #[test]
    fn disconnect_removes_local_credentials() {
        let path = std::env::temp_dir().join(format!("noah-gh-disc-{}.json", random_hex(4)));
        std::fs::write(&path, "{}").unwrap();
        let after = disconnect(&path).unwrap();
        assert!(!path.exists());
        assert!(!after.connected);
    }

    #[test]
    fn repo_list_uses_camel_case_clone_url() {
        let repo = GithubRepo {
            full_name: "acme/web".into(),
            default_branch: "main".into(),
            private: true,
            clone_url: "https://github.com/acme/web.git".into(),
        };
        let value = serde_json::to_value(repo).unwrap();
        assert_eq!(value["fullName"], "acme/web");
        assert_eq!(value["defaultBranch"], "main");
        assert_eq!(value["cloneUrl"], "https://github.com/acme/web.git");
        assert!(value.get("clone_url").is_none());
    }

    #[test]
    fn parses_repo_slugs() {
        assert_eq!(repo_slug("acme/web"), Some(("acme".into(), "web".into())));
        assert_eq!(
            repo_slug("https://github.com/acme/web.git"),
            Some(("acme".into(), "web".into()))
        );
        assert!(repo_slug("acme/web/extra").is_none());
        assert!(repo_slug("acme").is_none());
    }

    #[test]
    fn accepts_a_null_webhook_secret() {
        let auth = parse_conversion(&json!({
            "id": 7,
            "slug": "noah-test",
            "client_id": "cid",
            "client_secret": "csec",
            "pem": "-----BEGIN RSA PRIVATE KEY-----",
            "webhook_secret": null,
            "html_url": "https://github.com/apps/noah-test"
        }))
        .unwrap();
        assert_eq!(auth.app_id, 7);
        assert!(!auth.webhook_secret.is_empty());
    }

    #[test]
    fn form_escapes_manifest_and_query() {
        let html = manifest_form(&json!({"name":"a\"b"}), "s1");
        assert!(!html.contains("name=\"a\"b\""));
        assert!(html.contains("&quot;"));
        assert!(html.contains("name=\"manifest\""));
        assert_eq!(
            query_param("state=abc&code=xyz", "code").as_deref(),
            Some("xyz")
        );
    }
}
