use crate::store::Server;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Where services live on the host. One directory per service, each holding the
/// compose file the user pasted. The host is the source of truth: the app reads
/// this tree back instead of keeping its own copy.
pub const ROOT: &str = "/opt/noah";
/// Traefik lives here and owns :80/:443 for every routed service.
pub const GATEWAY: &str = "/opt/noah/gateway";
/// Docker network the gateway shares with every stack it routes to.
const NETWORK: &str = "noah";

/// Root may already be writable; otherwise try one passwordless sudo step so a
/// plain sudo user never sees a bare "permission denied".
pub(crate) const PRELUDE: &str = r#"set -e
root=/opt/noah
mkdir -p "$root" 2>/dev/null || sudo -n mkdir -p "$root" || true
if [ ! -w "$root" ]; then sudo -n chown -R "$(id -un)" "$root" || { echo "cannot write $root as $(id -un); run: sudo mkdir -p $root && sudo chown $(id -un) $root" >&2; exit 4; }; fi
"#;

#[derive(Debug, Clone, Serialize)]
pub struct ScannedContainer {
    pub name: String,
    pub state: String,
    /// `com.docker.compose.service` — the key inside the compose file.
    pub service: Option<String>,
    pub image: String,
    /// docker's own "2 days ago": when this container last (re)started.
    pub since: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScannedDomain {
    pub host: String,
    pub target: String,
    pub port: u16,
    /// The user asked for a certificate for this host.
    pub cert: bool,
    /// That certificate already exists in the gateway's ACME store.
    pub tls: bool,
    /// A parked hostname keeps its row and certificate but writes no labels.
    pub enabled: bool,
    /// The backend speaks h2c: Traefik must forward HTTP/2, not HTTP/1.1.
    pub grpc: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScannedVolume {
    /// The key in the compose file, without the project prefix docker adds.
    pub name: String,
    /// docker's own text, e.g. `45.2MB`.
    pub size: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScannedService {
    pub service: String,
    pub compose: String,
    /// Raw `.env` next to the compose file, empty when there is none.
    pub env: String,
    /// The `database` marker the app wrote when it created this service, as it
    /// sits on the host. Opaque here: only the app reads it.
    pub database: Option<String>,
    /// pgdog's config files when the stack carries a pool, so the app can show
    /// what is actually on the host.
    pub pgdog_toml: Option<String>,
    pub users_toml: Option<String>,
    pub domains: Vec<ScannedDomain>,
    pub containers: Vec<ScannedContainer>,
    pub volumes: Vec<ScannedVolume>,
    /// The `source.json` marker of a service created from git, as JSON.
    pub source: Option<String>,
    /// The `name` marker: the service's display name.
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Gateway {
    pub installed: bool,
    pub running: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Scan {
    pub gateway: Gateway,
    pub services: Vec<ScannedService>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Domain {
    pub host: String,
    /// compose service that receives this hostname
    pub target: String,
    /// container port it forwards to
    pub port: u16,
    #[serde(default = "cert_by_default")]
    pub cert: bool,
    /// A parked hostname: kept in the list, but written without Traefik labels,
    /// so nothing routes to it and its service may leave compose.yml.
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    /// gRPC (or any HTTP/2-only) backend on this port. Traefik talks HTTP/1.1
    /// to a backend unless told otherwise, which a gRPC server will not answer.
    #[serde(default)]
    pub grpc: bool,
}

fn cert_by_default() -> bool {
    true
}

fn enabled_by_default() -> bool {
    true
}

/// Lists compose files, their domains and every container, and matches
/// containers to a service by the directory compose ran from. That works
/// whatever project name `docker compose` chose.
const SCAN: &str = r#"
root=/opt/noah
acme=/opt/noah/gateway/acme/acme.json
has_cert() {
  [ -r "$acme" ] && grep -q "\"$1\"" "$acme" && return 0
  sudo -n grep -q "\"$1\"" "$acme" 2>/dev/null
}
if [ -f "$root/gateway/compose.yml" ]; then printf 'G\t1\n'; else printf 'G\t0\n'; fi
[ -d "$root" ] || exit 0
# Volume sizes come from one table for the whole host; each stack takes the rows
# docker names after its own directory (<project>_<key>), and the project is the
# directory's basename, not its path.
sizes=$(docker system df -v 2>/dev/null | awk '/^VOLUME NAME/{on=1;next} on&&NF==0{on=0} on&&NF>=3{print $1"|"$NF}')
for dir in "$root"/*/; do
  dir=${dir%/}
  [ -d "$dir" ] || continue
  [ "$dir" = "$root/gateway" ] && continue
  [ -r "$dir/compose.yml" ] && hex=$(od -An -v -tx1 "$dir/compose.yml" | tr -d ' \n') || hex=
  printf 'S\t%s\t%s\n' "$dir" "$hex"
  [ -r "$dir/.env" ] && envhex=$(od -An -v -tx1 "$dir/.env" | tr -d ' \n') || envhex=
  printf 'E\t%s\t%s\n' "$dir" "$envhex"
  [ -r "$dir/database" ] && dbhex=$(od -An -v -tx1 "$dir/database" | tr -d ' \n') || dbhex=
  printf 'B\t%s\t%s\n' "$dir" "$dbhex"
  [ -r "$dir/source.json" ] && srchex=$(od -An -v -tx1 "$dir/source.json" | tr -d ' \n') || srchex=
  printf 'A\t%s\t%s\n' "$dir" "$srchex"
  [ -r "$dir/name" ] && namehex=$(od -An -v -tx1 "$dir/name" | tr -d ' \n') || namehex=
  printf 'N\t%s\t%s\n' "$dir" "$namehex"
  if [ -r "$dir/pgdog.toml" ]; then
    printf 'P\t%s\t%s\n' "$dir" "$(od -An -v -tx1 "$dir/pgdog.toml" | tr -d ' \n')"
  fi
  if [ -r "$dir/users.toml" ]; then
    printf 'U\t%s\t%s\n' "$dir" "$(od -An -v -tx1 "$dir/users.toml" | tr -d ' \n')"
  fi
  printf '%s\n' "$sizes" | awk -F'|' -v d="$dir" -v p="${dir##*/}_" '$1 ~ "^" p { print "V\t" d "\t" substr($1, length(p)+1) "\t" $2 }'
  [ -r "$dir/domains" ] || continue
  printf 'D\t%s\t%s\n' "$dir" "$(od -An -v -tx1 "$dir/domains" | tr -d ' \n')"
  while IFS="$(printf '\t')" read -r host target port cert; do
    [ -n "$host" ] || continue
    if has_cert "$host"; then
      printf 'T\t%s\t1\n' "$host"
    else
      printf 'T\t%s\t0\n' "$host"
    fi
  done < "$dir/domains"
done
printf 'PS\n'
docker ps -a --format '{{.Names}}\t{{.State}}\t{{.Label "com.docker.compose.project.working_dir"}}\t{{.Label "com.docker.compose.service"}}\t{{.Image}}\t{{.RunningFor}}' 2>/dev/null || true
"#;

pub fn scan(server: &Server) -> Result<Scan> {
    let out = crate::ssh::run(server, SCAN)?;
    if !out.ok() {
        bail!("scan failed: {}", out.stderr.trim());
    }
    Ok(parse_scan(&out.stdout))
}

/// One container using an image, for the Images card's expanded list.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct ImageUse {
    pub container: String,
    pub state: String,
    /// stack directory name under `/opt/noah`, empty outside a stack
    pub stack: String,
    /// compose service name, empty when the container was not started by compose
    pub service: String,
}

/// One image on the host, as the Images card lists it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct Image {
    /// `sha256:…`, as `docker image rm` wants it
    pub id: String,
    pub repo: String,
    pub tag: String,
    pub size: String,
    /// no container, running or stopped, is built from it
    pub unused: bool,
    /// the gateway runs from it: deleting it would stop every hostname
    pub gateway: bool,
    /// containers built from this image and the stacks they belong to
    pub used_by: Vec<ImageUse>,
}

/// Images, then each container's image id and where it lives, then the gateway's
/// own. `docker ps` has no image-id column, so the ids come from `docker inspect`.
const IMAGES: &str = r#"
docker image ls --no-trunc --format '{{.ID}}	{{.Repository}}	{{.Tag}}	{{.Size}}' 2>/dev/null || true
printf 'C\n'
docker ps -aq 2>/dev/null | xargs -r docker inspect --format '{{.Image}}	{{.Name}}	{{.State.Status}}	{{with index .Config.Labels "com.docker.compose.project.working_dir"}}{{.}}{{end}}	{{with index .Config.Labels "com.docker.compose.service"}}{{.}}{{end}}' 2>/dev/null | tr -d '\r'
printf 'G\n'
docker ps -aq --filter 'label=com.docker.compose.project.working_dir=/opt/noah/gateway' 2>/dev/null | xargs -r docker inspect --format '{{.Image}}' 2>/dev/null | tr -d '\r' | sort -u
"#;

pub fn images(server: &Server) -> Result<Vec<Image>> {
    let out = crate::ssh::run(server, IMAGES)?;
    if !out.ok() {
        bail!("listing images: {}", out.stderr.trim());
    }
    Ok(parse_images(&out.stdout))
}

fn parse_images(stdout: &str) -> Vec<Image> {
    let mut images: Vec<Image> = Vec::new();
    let mut section = 'i';
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut gateway_ids: HashSet<String> = HashSet::new();
    let mut uses: HashMap<String, Vec<ImageUse>> = HashMap::new();
    for line in stdout.lines() {
        if matches!(line.trim(), "C" | "G") {
            section = line.trim().chars().next().unwrap_or('i');
            continue;
        }
        if section != 'i' {
            let fields: Vec<&str> = line.split('\t').collect();
            let id = fields[0].trim().trim_start_matches("sha256:");
            if id.is_empty() {
                continue;
            }
            if section == 'C' {
                used_ids.insert(id.to_string());
                if fields.len() >= 5 {
                    let dir = fields[3].trim().trim_end_matches('/');
                    let stack = dir.rsplit('/').next().unwrap_or("").to_string();
                    uses.entry(id.to_string()).or_default().push(ImageUse {
                        container: fields[1].trim().trim_start_matches('/').to_string(),
                        state: fields[2].trim().to_string(),
                        stack: if dir.is_empty() { String::new() } else { stack },
                        service: fields[4].trim().to_string(),
                    });
                }
            } else {
                gateway_ids.insert(id.to_string());
            }
            continue;
        }
        let mut fields = line.split('\t');
        let (Some(id), Some(repo), Some(tag), Some(size)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        images.push(Image {
            id: id.to_string(),
            repo: repo.to_string(),
            tag: tag.to_string(),
            size: size.to_string(),
            unused: false,
            gateway: false,
            used_by: Vec::new(),
        });
    }
    for list in uses.values_mut() {
        list.sort_by(|a, b| {
            (&a.stack, &a.service, &a.container).cmp(&(&b.stack, &b.service, &b.container))
        });
    }
    for image in &mut images {
        let bare = image.id.trim_start_matches("sha256:");
        image.unused = !used_ids.contains(bare);
        image.gateway = gateway_ids.contains(bare);
        image.used_by = uses.get(bare).cloned().unwrap_or_default();
    }
    images
}

/// Deletes images by id. No `-f`: an image a container still runs from has to
/// fail, not take the container with it — and the gateway is never deleted here,
/// because the hostnames of every stack go with it.
pub fn remove_images(server: &Server, ids: &[String]) -> Result<()> {
    if ids.is_empty() {
        bail!("no images to remove");
    }
    for id in ids {
        let bare = id.trim().trim_start_matches("sha256:");
        if bare.len() < 12 || bare.len() > 64 || !bare.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("{id} is not an image id");
        }
    }
    let all = images(server)?;
    for id in ids {
        let bare = id.trim().trim_start_matches("sha256:");
        let Some(image) = all
            .iter()
            .find(|image| image.id.trim_start_matches("sha256:") == bare)
        else {
            continue;
        };
        if image.gateway {
            bail!("the gateway runs from that image; removing it would stop every hostname");
        }
        if !image.unused {
            bail!(
                "{} is still used by a container; stop or remove it first",
                image.id
            );
        }
    }
    let list: Vec<String> = ids.iter().map(|id| format!("'{}'", id.trim())).collect();
    let script = format!("docker rmi {} 2>&1\n", list.join(" "));
    let out = crate::ssh::run(server, &script)?;
    if !out.ok() {
        bail!("removing images: {}", explain(out.stderr.trim()));
    }
    Ok(())
}

/// Pulls one image by reference. The container keeps the image it started with,
/// so this is half an update: `up` (Deploy) is the other half.
pub fn pull_image(server: &Server, reference: &str) -> Result<String> {
    let reference = reference.trim();
    // The reference goes into a shell line, so nothing but what a registry name
    // can hold gets through.
    if reference.is_empty()
        || !reference
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-:/@".contains(c))
    {
        bail!("{reference} is not an image reference");
    }
    // `docker pull … | tail` would report tail's exit status, not docker's.
    let script = format!(
        "out=$(docker pull '{reference}' 2>&1); code=$?\nprintf '%s\\n' \"$out\" | tail -3\nexit $code\n"
    );
    let out = crate::ssh::run_with_timeout(server, &script, crate::ssh::LONG_TIMEOUT)?;
    if !out.ok() {
        bail!("pulling {reference}: {}", explain(out.stderr.trim()));
    }
    Ok(out.stdout.trim().to_string())
}

/// One `docker stats` sample summed over every container in a stack.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct Stats {
    /// percent of all cores
    pub cpu: f64,
    /// percent of host memory
    pub mem: f64,
    /// bytes since each container started; the UI turns two samples into a rate
    pub net_rx: u64,
    pub net_tx: u64,
}

/// One stored sample, as the Monitoring tab reads it back.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct Sample {
    /// unix seconds
    pub at: u64,
    pub cpu: f64,
    pub mem: f64,
    pub net_rx: u64,
    pub net_tx: u64,
}

/// `docker stats` has no label filter, so the ids come from `docker ps` first.
const STATS: &str = r#"
root=/opt/noah
[ -d "$root" ] || exit 0
for dir in "$root"/*/; do
  dir=${dir%/}
  [ "$dir" = "$root/gateway" ] && continue
  ids=$(docker ps -q --filter "label=com.docker.compose.project.working_dir=$dir" 2>/dev/null)
  [ -n "$ids" ] || continue
  printf 'S\t%s\n' "${dir##*/}"
  docker stats --no-stream --format '{{.CPUPerc}}\t{{.MemPerc}}\t{{.NetIO}}' $ids 2>/dev/null || true
done
"#;

/// One sample per stack that has a running container; the rest are absent.
pub fn stats_all(server: &Server) -> Result<Vec<(String, Stats)>> {
    let out = crate::ssh::run(server, STATS)?;
    if !out.ok() {
        bail!("docker stats: {}", out.stderr.trim());
    }
    Ok(parse_stats(&out.stdout))
}

fn parse_stats(stdout: &str) -> Vec<(String, Stats)> {
    let mut rows: Vec<(String, Stats)> = Vec::new();
    // Index of the stack the next stats line belongs to; `None` after a directory
    // name the app would never have created, so its numbers are not misread as
    // the previous stack's.
    let mut current: Option<usize> = None;
    for line in stdout.lines() {
        if let Some(name) = line.strip_prefix("S\t") {
            current = valid(name).then(|| {
                rows.push((name.to_string(), Stats::default()));
                rows.len() - 1
            });
            continue;
        }
        let (Some(index), Some((cpu, mem, net))) = (current, split3(line)) else {
            continue;
        };
        let stats = &mut rows[index].1;
        stats.cpu += percent(cpu);
        stats.mem += percent(mem);
        let (rx, tx) = net.split_once('/').unwrap_or((net, "0"));
        stats.net_rx += size(rx);
        stats.net_tx += size(tx);
    }
    rows
}

fn split3(line: &str) -> Option<(&str, &str, &str)> {
    let mut fields = line.split('\t');
    Some((fields.next()?, fields.next()?, fields.next()?))
}

/// `12.50%`, or `--` while a container has no CPU numbers yet.
fn percent(value: &str) -> f64 {
    value.trim().trim_end_matches('%').parse().unwrap_or(0.0)
}

/// `1.2kB` or `3.4MiB`: docker prints SI units for network and binary for memory.
fn size(value: &str) -> u64 {
    let value = value.trim();
    let cut = value
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(cut);
    let number: f64 = number.trim().parse().unwrap_or(0.0);
    let multiplier = match unit {
        "B" => 1.0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        "KiB" => 1024.0,
        "MiB" => 1024f64.powi(2),
        "GiB" => 1024f64.powi(3),
        "TiB" => 1024f64.powi(4),
        _ => 1.0,
    };
    (number * multiplier) as u64
}

/// Creates the directory only. The compose file is pasted in the app afterwards
/// and saved from the General tab, which is also where it gets validated.
pub fn create(server: &Server, service: &str) -> Result<()> {
    let out = crate::ssh::run(server, &create_script(service)?)?;
    if !out.ok() {
        bail!("creating service: {}", out.stderr.trim());
    }
    Ok(())
}

fn create_script(service: &str) -> Result<String> {
    if !valid(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    if service == "gateway" {
        bail!("the gateway is installed by the app and cannot be created here");
    }
    let path = format!("{ROOT}/{service}");
    Ok(format!(
        "{PRELUDE}if [ -e '{path}' ]; then echo 'a service with that name already exists' >&2; exit 3; fi\nmkdir -p '{path}'\n"
    ))
}

/// Saves the hostnames and the Traefik labels they need, then recreates the
/// stack so the gateway picks them up. The user's compose.yml is never touched:
/// labels go into compose.override.yml, which compose merges automatically.
/// Overwrites the compose file and re-applies the stack, so an edit made in the
/// app actually reaches the host.
pub fn update_compose(server: &Server, service: &str, compose: &str) -> Result<()> {
    let script = compose_script(service, compose)?;
    // `up` may have to pull an image first: not a two-minute job.
    let out = crate::ssh::run_with_timeout(server, &script, crate::ssh::LONG_TIMEOUT)?;
    if !out.ok() {
        bail!("saving compose: {}", explain(out.stderr.trim()));
    }
    Ok(())
}

fn compose_script(service: &str, compose: &str) -> Result<String> {
    if !valid(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    if compose.trim().is_empty() {
        bail!("compose file is empty");
    }
    let path = format!("{ROOT}/{service}");
    let mut script = format!("{PRELUDE}mkdir -p '{path}'\ncd '{path}'\n");
    // Validate the new text first: a broken paste must not replace a compose
    // file that currently works.
    heredoc(&mut script, ".noah-compose-check.yml", compose);
    script.push_str(
        "docker compose -f .noah-compose-check.yml config --quiet 2>&1 || { rm -f .noah-compose-check.yml; exit 7; }\n",
    );
    // Which services this file declares; the override has to match it exactly.
    script.push_str(
        "docker compose -f .noah-compose-check.yml config --services 2>/dev/null | tr -d '\\r' > .noah-stack.txt\n",
    );
    // An enabled hostname whose service just left the file would keep its row but
    // lose its labels, so the stack would come up with a dead hostname.
    script.push_str(
        "if [ -r domains ] && [ -s .noah-stack.txt ]; then\n\
         stranded=$(awk -F'\\t' -v list=\"$(tr '\\n' ' ' < .noah-stack.txt)\" 'BEGIN{n=split(list,a,\" \");for(i=1;i<=n;i++)ok[a[i]]=1} ($5==\"\" || $5==\"1\") && !($2 in ok){printf \"%s%s (still routed to %s)\", sep, $1, $2; sep=\", \"}' domains)\n\
         if [ -n \"$stranded\" ]; then rm -f .noah-compose-check.yml .noah-stack.txt; echo \"$stranded — disable it in the Domains tab first\" >&2; exit 8; fi\n\
         fi\n",
    );
    // The outgoing file is kept: a valid but wrong edit is the one mistake that
    // validation cannot catch, and the host keeps no history of its own.
    script.push_str("[ -f compose.yml ] && cp compose.yml compose.yml.bak\n");
    script.push_str("mv .noah-compose-check.yml compose.yml\n");
    // A file from an older version kept its 0644: secrets may be inlined here.
    script.push_str("chmod 600 compose.yml compose.yml.bak 2>/dev/null || true\n");
    // The override was written for the stack of the last domains save, so an
    // entry for a service this file dropped would break the merge below.
    script.push_str(
        "if [ -s .noah-stack.txt ] && [ -f compose.override.yml ]; then\n\
         awk 'NR==FNR{keep[$0]=1;next} /^  \"/{name=$0;sub(/^  \"/,\"\",name);sub(/\":$/,\"\",name);skip=!(name in keep)} /^networks:/{skip=0} !skip' .noah-stack.txt compose.override.yml > .noah-override.tmp && mv .noah-override.tmp compose.override.yml\n\
         fi\nrm -f .noah-stack.txt .noah-override.tmp\n",
    );
    apply(&mut script, &path);
    Ok(script)
}

/// Writes the service's `.env` (0600) next to its compose file, where compose
/// reads it for `${VAR}` interpolation. The caller reapplies the stack so the
/// containers pick the values up.
pub fn write_env(server: &Server, service: &str, env: &str) -> Result<()> {
    let script = env_script(service, env)?;
    let out = crate::ssh::run(server, &script)?;
    if !out.ok() {
        bail!("saving environment: {}", out.stderr.trim());
    }
    Ok(())
}

fn env_script(service: &str, env: &str) -> Result<String> {
    if !valid(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    let path = format!("{ROOT}/{service}");
    let mut script = format!("{PRELUDE}mkdir -p '{path}'\n");
    if env.trim().is_empty() {
        script.push_str(&format!("rm -f '{path}/.env'\n"));
    } else {
        heredoc(&mut script, &format!("{path}/.env"), env);
        script.push_str(&format!("chmod 600 '{path}/.env'\n"));
    }
    Ok(script)
}

/// Extra files a service the app generated itself needs next to its compose
/// file. Everything else in that directory belongs to the user, so only these
/// names are accepted.
const WRITABLE: [&str; 4] = ["database", "name", "pgdog.toml", "users.toml"];

/// Writes the app's own files beside a service's compose file: the marker a
/// later scan reads to know what the service is, and the pool's config. The
/// stack is left running — this is config only, `up` stays a separate step.
pub fn write_files(server: &Server, service: &str, files: &[(String, String)]) -> Result<()> {
    let script = files_script(service, files)?;
    let out = crate::ssh::run(server, &script)?;
    if !out.ok() {
        bail!("saving service files: {}", out.stderr.trim());
    }
    Ok(())
}

fn files_script(service: &str, files: &[(String, String)]) -> Result<String> {
    if !valid(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    if files.is_empty() {
        bail!("no files to write");
    }
    let path = format!("{ROOT}/{service}");
    let mut script = format!("{PRELUDE}mkdir -p '{path}'\n");
    for (name, body) in files {
        if !WRITABLE.contains(&name.as_str()) {
            bail!("{name} is not a file this app writes");
        }
        if name == "database" {
            // The app parses this back as JSON; a truncated marker would turn a
            // database into a plain stack with nothing left to say so.
            serde_json::from_str::<serde_json::Value>(body)
                .map_err(|_| anyhow::anyhow!("the database marker is not JSON"))?;
        }
        let body = if name == "name" {
            let display = body.trim();
            if display.is_empty()
                || display.chars().count() > 80
                || display.chars().any(char::is_control)
            {
                bail!("the service name must be 1-80 characters on one line");
            }
            display
        } else {
            body.as_str()
        };
        heredoc(&mut script, &format!("{path}/{name}"), body);
    }
    Ok(script)
}

/// Opens a published port to the sources it should accept, in the host firewall.
///
/// Only ever adds rules — whoever runs this server may have rules of their own.
/// Returns the firewall's own word on whether a rule is in force, so the app can
/// say so instead of implying protection that isn't there: `active` when the
/// rules count, otherwise `inactive` or `absent`.
pub fn allow_port(server: &Server, port: u16, allow: &[String]) -> Result<String> {
    let script = allow_script(port, allow)?;
    let out = crate::ssh::run(server, &script)?;
    if !out.ok() {
        bail!("firewall: {}", out.stderr.trim());
    }
    Ok(out
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("STATUS\t"))
        .unwrap_or("unknown")
        .trim()
        .to_string())
}

fn allow_script(port: u16, allow: &[String]) -> Result<String> {
    if allow.is_empty() {
        bail!("no source addresses given");
    }
    for entry in allow {
        if !valid_address(entry) {
            bail!("{entry} is not an address or a subnet");
        }
    }
    // -n: never prompt, so a missing passwordless sudo fails loudly instead of
    // hanging a background command.
    let mut script = format!(
        "{PRELUDE}\ncommand -v ufw >/dev/null 2>&1 || {{ printf 'STATUS\\tabsent\\n'; exit 0; }}\n\
         status=$(sudo -n ufw status | awk 'NR==1{{print $2}}')\n\
         printf 'STATUS\\t%s\\n' \"$status\"\n\
         [ \"$status\" = active ] || exit 0\n"
    );
    for entry in allow {
        script.push_str(&format!(
            "sudo -n ufw allow from {entry} to any port {port} proto tcp\n"
        ));
    }
    Ok(script)
}

/// An address or subnet as typed. Only characters that cannot carry anything into
/// a shell, and at least one digit, because this text reaches a root command.
fn valid_address(entry: &str) -> bool {
    !entry.is_empty()
        && entry.len() <= 60
        && entry.chars().any(|c| c.is_ascii_digit())
        && entry
            .chars()
            .all(|c| c.is_ascii_hexdigit() || matches!(c, '.' | ':' | '/'))
}

/// Runs `docker compose config` over the text the user is about to save, so the
/// Validate button reports compose's own complaint instead of a fake toast. On
/// success it returns the compose services the text declares — the stack the
/// next `up` will create.
pub fn validate_compose(server: &Server, service: &str, compose: &str) -> Result<Vec<String>> {
    if !valid(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    if compose.trim().is_empty() {
        bail!("compose file is empty");
    }
    let path = format!("{ROOT}/{service}");
    let mut script = format!("cd '{path}'\n");
    heredoc(&mut script, ".noah-compose-check.yml", compose);
    script.push_str(
        "docker compose -f .noah-compose-check.yml config --quiet 2>&1; code=$?; \
         [ $code -eq 0 ] && docker compose -f .noah-compose-check.yml config --services 2>/dev/null; \
         rm -f .noah-compose-check.yml; exit $code\n",
    );
    let out = crate::ssh::run(server, &script)?;
    if !out.ok() {
        bail!("{}", last_lines(&out.stdout, 6));
    }
    Ok(parsed_services(&out.stdout))
}

/// The compose services `config --services` printed, minus any warnings compose
/// mixes into stdout.
fn parsed_services(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty() && !line.starts_with("WARN") && !line.contains("level=warning")
        })
        .map(str::to_string)
        .collect()
}

/// One `compose up` the app ran. The host keeps no such history, so we do.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Deployment {
    pub id: String,
    /// unix seconds; the UI formats it, so no date library is needed here
    pub started: u64,
    pub seconds: u64,
    pub status: String,
    pub image: String,
}

/// Restarts the containers of a stack as they are: no recreate, so the volumes,
/// the env and the image stay untouched. Returns docker's own last line.
pub fn restart(server: &Server, service: &str) -> Result<String> {
    compose_verb(server, service, "restart")
}

/// Stops the containers and leaves everything else alone. `start` brings them
/// back from the same files, which is why a stopped stack is not the same thing
/// as a removed one.
pub fn stop(server: &Server, service: &str) -> Result<String> {
    compose_verb(server, service, "stop")
}

/// Starts the containers that are already defined, without recreating them.
pub fn start(server: &Server, service: &str) -> Result<String> {
    compose_verb(server, service, "start")
}

fn compose_verb(server: &Server, service: &str, verb: &str) -> Result<String> {
    if !valid(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    let script = format!(
        "cd {ROOT}/{service} || {{ echo 'there is no stack at {ROOT}/{service}' >&2; exit 2; }}\n\
         out=$(docker compose {verb} 2>&1); code=$?\n\
         printf '%s\\n' \"$out\" | tail -20\n\
         exit $code\n"
    );
    let out = crate::ssh::run(server, &script)?;
    if !out.ok() {
        let reason = out
            .stdout
            .lines()
            .chain(out.stderr.lines())
            .rfind(|line| !line.trim().is_empty())
            .unwrap_or("no output");
        bail!("docker compose {verb} failed: {reason}");
    }
    Ok(out
        .stdout
        .lines()
        .last()
        .unwrap_or_default()
        .trim()
        .to_string())
}

/// Reconciles the stack as it already sits on the host, streaming compose's
/// output line by line. A failed `up` still returns the run so the caller can
/// record it; `error` carries the reason.
pub fn deploy_stream(
    server: &Server,
    service: &str,
    token: Option<&str>,
    on_line: impl FnMut(&str),
) -> Result<(Deployment, Option<String>)> {
    if !valid(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    let started = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let path = format!("{ROOT}/{service}");
    let mut script = String::new();
    let source = crate::ssh::run(
        server,
        &format!("cat '{ROOT}/{service}/source.json' 2>/dev/null || true"),
    )
    .ok()
    .and_then(|out| crate::apps::parse_source(&out.stdout));
    if let Some(source) = source {
        if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
            script.push_str(&crate::apps::token_script(service, token)?);
        }
        script.push_str(&crate::apps::prepare_script(service, &source)?);
        script.push_str(&format!("cd '{path}'\n"));
        script.push_str("if [ -x '.noah-askpass.sh' ]; then export GIT_ASKPASS=\"$PWD/.noah-askpass.sh\" GIT_TERMINAL_PROMPT=0; fi\n");
        script.push_str("docker compose up -d --remove-orphans --build\n");
    } else {
        apply(&mut script, &path);
    }
    let clock = Instant::now();
    let out = crate::ssh::run_stream(server, &script, on_line)?;
    let failed = !out.ok();
    let deployment = Deployment {
        id: format!("{started}-{service}"),
        started,
        seconds: clock.elapsed().as_secs(),
        status: if failed { "failed" } else { "success" }.into(),
        image: out
            .stdout
            .lines()
            .find_map(|line| {
                line.split_whitespace()
                    .find(|word| word.contains(':') && !word.starts_with('/'))
            })
            .unwrap_or("compose")
            .to_string(),
    };
    // run_stream merges stderr in, so the reason is the last real line.
    let error = failed.then(|| {
        let tail = out
            .stdout
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("compose failed");
        format!("deploying: {}", explain(tail.trim()))
    });
    Ok((deployment, error))
}

pub fn save_domains(server: &Server, service: &str, domains: &[Domain]) -> Result<()> {
    let stack = stack(server, service)?;
    let script = save_domains_script(service, domains, &stack)?;
    let out = crate::ssh::run_with_timeout(server, &script, crate::ssh::LONG_TIMEOUT)?;
    if !out.ok() {
        bail!("saving domains: {}", explain(out.stderr.trim()));
    }
    Ok(())
}

/// Ask compose for its own service list instead of parsing YAML: volumes and
/// networks sit at the same indentation and are easy to mistake for services.
pub fn stack(server: &Server, service: &str) -> Result<Vec<String>> {
    let out = crate::ssh::run(server, &stack_script(service)?)?;
    if !out.ok() {
        bail!("reading compose services: {}", out.stderr.trim());
    }
    let mut stack = Vec::new();
    for line in out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if !valid_target(line) {
            bail!("unexpected service name {line} in compose.yml");
        }
        stack.push(line.to_string());
    }
    if stack.is_empty() {
        bail!("compose.yml has no services");
    }
    Ok(stack)
}

fn stack_script(service: &str) -> Result<String> {
    if !valid(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    Ok(format!(
        "cd '{ROOT}/{service}' && docker compose -f compose.yml config --services 2>&1\n"
    ))
}

/// Last `tail` lines across the stack, as `docker compose logs` prints them.
pub fn logs(server: &Server, service: &str, tail: u32, target: Option<&str>) -> Result<String> {
    let script = logs_script(service, tail, target, false)?;
    let out = crate::ssh::run(server, &script)?;
    if !out.ok() {
        bail!("reading logs: {}", out.stderr.trim());
    }
    Ok(out
        .stdout
        .lines()
        .map(crate::strip_ansi)
        .collect::<Vec<_>>()
        .join("\n"))
}

/// `docker compose logs` for the whole stack, or for one compose service when
/// `target` names one.
pub fn logs_script(service: &str, tail: u32, target: Option<&str>, follow: bool) -> Result<String> {
    if !valid(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    let filter = match target {
        Some(name) if valid_target(name) => format!(" {name}"),
        Some(_) => bail!("that is not a compose service name"),
        None => String::new(),
    };
    let tail = tail.clamp(1, 5_000);
    let follow = if follow { "--follow " } else { "" };
    Ok(format!(
        "cd '{ROOT}/{service}' && docker compose logs {follow}--tail {tail} --no-color{filter} 2>&1\n"
    ))
}

fn save_domains_script(service: &str, domains: &[Domain], stack: &[String]) -> Result<String> {
    if !valid(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    if stack.is_empty() {
        bail!("compose.yml has no services to route to");
    }
    let mut targets: Vec<String> = Vec::new();
    for target in stack {
        if !valid_target(target) {
            bail!("{target} is not a compose service");
        }
        if !targets.contains(target) {
            targets.push(target.clone());
        }
    }
    let mut seen = HashSet::new();
    for domain in domains {
        if !valid_host(&domain.host) {
            bail!("{} is not a hostname", domain.host);
        }
        if !valid_target(&domain.target) {
            bail!("{} is not a compose service", domain.target);
        }
        // A parked hostname may outlive its service: disabling it first is how a
        // hostname stays configured while its block leaves compose.yml.
        if domain.enabled && !targets.contains(&domain.target) {
            bail!("{} is not a service in this compose file", domain.target);
        }
        if !seen.insert(domain.host.clone()) {
            bail!("{} is already on this service", domain.host);
        }
    }

    let dir = format!("{ROOT}/{service}");
    let mut script = format!("{PRELUDE}mkdir -p '{dir}'\n");
    write_domains(&mut script, &dir, domains, &targets);
    apply(&mut script, &dir);
    Ok(script)
}

/// Writes the hostname list and the Traefik override that reads it. An empty
/// list removes both files, so a stack with no hostnames needs no override.
fn write_domains(script: &mut String, dir: &str, domains: &[Domain], targets: &[String]) {
    if domains.is_empty() {
        script.push_str(&format!(
            "rm -f '{dir}/domains' '{dir}/compose.override.yml'\n"
        ));
        return;
    }
    let list: String = domains
        .iter()
        .map(|d| {
            format!(
                "{}\t{}\t{}\t{}\t{}\t{}\n",
                d.host,
                d.target,
                d.port,
                u8::from(d.cert),
                u8::from(d.enabled),
                u8::from(d.grpc)
            )
        })
        .collect();
    heredoc(script, &format!("{dir}/domains"), &list);
    heredoc(
        script,
        &format!("{dir}/compose.override.yml"),
        &override_file(domains, targets),
    );
}

/// Installs the shared Traefik gateway on first use, then makes sure it is up.
pub fn install_gateway(server: &Server, email: &str) -> Result<()> {
    let script = gateway_script(email)?;
    let out = crate::ssh::run_with_timeout(server, &script, crate::ssh::LONG_TIMEOUT)?;
    if !out.ok() {
        bail!("installing the gateway: {}", explain(out.stderr.trim()));
    }
    Ok(())
}

fn gateway_script(email: &str) -> Result<String> {
    let email = email.trim();
    if email.len() < 5
        || !email.contains('@')
        || email
            .chars()
            .any(|c| c.is_whitespace() || "'\"\\$`".contains(c))
    {
        bail!("enter the email Let's Encrypt should use");
    }
    let dir = GATEWAY;
    // Traefik refuses to start unless acme.json is 0600, and creating it here
    // keeps the certificate store out of a world-readable mode on first boot.
    // An existing file is kept, never truncated.
    let mut script = format!(
        "{PRELUDE}mkdir -p '{dir}/acme'\n\
         [ -e '{dir}/acme/acme.json' ] || install -m 600 /dev/null '{dir}/acme/acme.json'\n\
         chmod 600 '{dir}/acme/acme.json'\n\
         if [ ! -e '{dir}/compose.yml' ]; then\n"
    );
    heredoc(
        &mut script,
        &format!("{dir}/compose.yml"),
        &gateway_compose(email),
    );
    script.push_str("fi\n");
    apply(&mut script, dir);
    Ok(script)
}

/// What the hostname resolves to right now, asked from the server itself. The
/// UI compares it with the server address.
pub fn verify_domain(server: &Server, host: &str) -> Result<Option<String>> {
    if !valid_host(host) {
        bail!("{host} is not a hostname");
    }
    let out = crate::ssh::run(
        server,
        &format!("getent ahostsv4 '{host}' | awk '{{print $1; exit}}'\n"),
    )?;
    let ip = out.stdout.lines().next().unwrap_or_default().trim();
    Ok((!ip.is_empty()).then(|| ip.to_string()))
}

/// Stops the stack, then removes its directory. `down` has to run first because
/// compose reads the project from that directory. `force` skips `down` and only
/// deletes the files: the escape hatch for a stack compose cannot stop.
pub fn delete_service(
    server: &Server,
    service: &str,
    volumes: bool,
    images: bool,
    force: bool,
) -> Result<()> {
    delete_service_stream(server, service, volumes, images, force, |_| {})
}

/// The long form: `docker compose down` prints one line per container as it
/// stops and removes it, so the UI can show the job as it happens.
pub fn delete_service_stream(
    server: &Server,
    service: &str,
    volumes: bool,
    images: bool,
    force: bool,
    on_line: impl FnMut(&str),
) -> Result<()> {
    let out = crate::ssh::run_stream(
        server,
        &delete_script(service, volumes, images, force)?,
        on_line,
    )?;
    if !out.ok() {
        bail!("deleting service: {}", last_lines(&out.stdout, 4));
    }
    Ok(())
}

fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines[lines.len().saturating_sub(count)..].join("\n")
}

fn delete_script(service: &str, volumes: bool, images: bool, force: bool) -> Result<String> {
    if !valid(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    if service == "gateway" {
        bail!("the gateway owns :80 and :443 for every domain; it cannot be deleted here");
    }
    let dir = format!("{ROOT}/{service}");
    let mut flags = String::from("--remove-orphans");
    if volumes {
        flags.push_str(" --volumes");
    }
    if images {
        flags.push_str(" --rmi all");
    }
    let guard = format!("if [ ! -d '{dir}' ]; then echo 'no such service' >&2; exit 5; fi\n");
    if force {
        return Ok(format!("{guard}rm -rf '{dir}'\n"));
    }
    // `down` must succeed before anything is deleted: a half-stopped stack whose
    // files are gone is invisible to the app and still holds its ports.
    Ok(format!(
        "{guard}if [ -f '{dir}/compose.yml' ] || [ -f '{dir}/compose.yaml' ] || [ -f '{dir}/docker-compose.yml' ]; then\n  cd '{dir}' && docker compose down {flags} || {{ echo 'docker compose down failed; {dir} left in place' >&2; exit 6; }}\nfi\ncd / && rm -rf '{dir}'\n"
    ))
}

/// Stops and removes every container of one compose service, streaming compose's
/// own lines. The compose file is left alone: the next `up` recreates what this
/// removed, so it is a stop-gap until the user edits the file itself.
///
/// A scaled service loses all its replicas — that is compose's own unit of
/// removal; dropping one replica is a scale change, not an `rm`.
pub fn remove_containers_stream(
    server: &Server,
    service: &str,
    target: &str,
    images: bool,
    volumes: bool,
    on_line: impl FnMut(&str),
) -> Result<()> {
    let out = crate::ssh::run_stream(
        server,
        &remove_containers_script(service, target, images, volumes)?,
        on_line,
    )?;
    if !out.ok() {
        bail!("removing containers: {}", last_lines(&out.stdout, 4));
    }
    Ok(())
}

fn remove_containers_script(
    service: &str,
    target: &str,
    images: bool,
    volumes: bool,
) -> Result<String> {
    if !valid(service) {
        bail!("service must be lowercase letters, digits and dashes");
    }
    if service == "gateway" {
        bail!("the gateway owns :80 and :443 for every domain; it cannot be changed here");
    }
    if !valid_target(target) {
        bail!("that is not a compose service name");
    }
    let dir = format!("{ROOT}/{service}");
    // `-s` stops first, `-f` skips the prompt, `-v` takes anonymous volumes along.
    let flags = if volumes { "-sfv" } else { "-sf" };
    let mut script = format!(
        "if [ ! -d '{dir}' ]; then echo 'no such service' >&2; exit 5; fi\ncd '{dir}' || exit 5\n"
    );
    // Container removal is the first step of dropping a service from compose.yml,
    // and a hostname still pointing here is what makes the next save fail with a
    // compose merge error. Say so before anything is removed.
    script.push_str(&format!(
        "if [ -r domains ]; then\n\
         routed=$(awk -F'\\t' -v t='{target}' '$2==t && ($5==\"\" || $5==\"1\"){{printf \"%s%s\", sep, $1; sep=\", \"}}' domains)\n\
         if [ -n \"$routed\" ]; then echo \"$routed is routed to {target} — disable that hostname in the Domains tab first\" >&2; exit 6; fi\n\
         fi\n"
    ));
    if images {
        // Read the tags before `rm` takes the containers that carry them: compose
        // has no `--rmi`, so the images are a separate step. `-a` includes stopped.
        script.push_str(&format!(
            "imgs=$(docker compose ps -aq '{target}' 2>/dev/null | xargs -r docker inspect --format '{{{{.Config.Image}}}}' 2>/dev/null | sort -u)\n"
        ));
    }
    script.push_str(&format!("docker compose rm {flags} '{target}' || true\n"));
    if images {
        // `|| true`: an image another stack still needs must not fail the whole job.
        script.push_str("[ -n \"$imgs\" ] && docker rmi $imgs || true\n");
    }
    Ok(script)
}

/// Compose's missing-network error names the network but not the file to edit.
fn explain(stderr: &str) -> String {
    if !stderr.contains("declared as external, but could not be found") {
        return stderr.to_string();
    }
    let network = stderr.split_whitespace().nth(1).unwrap_or("that network");
    format!(
        "{stderr}\n`{network}` is marked `external: true` in this service's compose.yml but does not exist on the server. Remove it from compose.yml (left over from another panel, usually), then save again."
    )
}

fn apply(script: &mut String, dir: &str) {
    script.push_str(&format!(
        "cd '{dir}' && docker compose up -d --remove-orphans\n"
    ));
}

/// Writes `body` to `path` with a delimiter the pasted text cannot close.
pub(crate) fn heredoc_pub(script: &mut String, path: &str, body: &str) {
    heredoc(script, path, body)
}

pub(crate) fn valid_host_pub(host: &str) -> bool {
    valid_host(host)
}

pub(crate) fn heredoc(script: &mut String, path: &str, body: &str) {
    let marker = format!(
        "NOAH_EOF_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default()
    );
    // A compose file and an env file can both hold secrets: create them 0600
    // instead of relying on a chmod that runs after the bytes are on disk.
    script.push_str(&format!("umask 077\ncat > {path} <<'{marker}'\n{body}"));
    if !body.ends_with('\n') {
        script.push('\n');
    }
    script.push_str(&format!("{marker}\n"));
}

/// Every service joins `noah`, not just the routed ones: a service that only
/// lists `noah` leaves its compose default network, so the rest of the stack
/// would stop resolving it. Services with their own networks keep them too,
/// because compose appends list values.
fn override_file(domains: &[Domain], stack: &[String]) -> String {
    let mut out = String::from(
        "# Written by Noah from the domains tab. Edits here are overwritten.\nservices:\n",
    );
    for target in stack {
        // Parked hostnames keep their row and certificate but write no labels,
        // so the gateway stops answering for them.
        let list: Vec<&Domain> = domains
            .iter()
            .filter(|d| &d.target == target && d.enabled)
            .collect();
        out.push_str(&format!("  \"{target}\":\n"));
        if !list.is_empty() {
            out.push_str("    labels:\n");
            out.push_str("      - traefik.enable=true\n");
            out.push_str(&format!("      - traefik.docker.network={NETWORK}\n"));
        }
        for domain in list {
            let router = router(&domain.host);
            out.push_str(&format!(
                "      - \"traefik.http.routers.{router}.rule=Host(`{}`)\"\n",
                domain.host
            ));
            // A router only gets `websecure` when it actually terminates TLS;
            // otherwise Traefik expects a certificate it will never have.
            if domain.cert {
                out.push_str(&format!(
                    "      - traefik.http.routers.{router}.entrypoints=websecure\n"
                ));
                out.push_str(&format!(
                    "      - traefik.http.routers.{router}.tls.certresolver=le\n"
                ));
            } else {
                out.push_str(&format!(
                    "      - traefik.http.routers.{router}.entrypoints=web\n"
                ));
            }
            out.push_str(&format!(
                "      - \"traefik.http.services.{router}.loadbalancer.server.port={}\"\n",
                domain.port
            ));
            // Traefik defaults the backend to HTTP/1.1; gRPC needs cleartext
            // HTTP/2 (h2c). Per router, so a REST hostname on the same
            // container keeps its own service and stays on HTTP/1.1.
            if domain.grpc {
                out.push_str(&format!(
                    "      - traefik.http.services.{router}.loadbalancer.server.scheme=h2c\n"
                ));
            }
            // Traefik only guesses a router's backend when the container has a
            // single service. A second hostname makes it two, and a router it
            // cannot bind answers 404 — so each router names its own service.
            out.push_str(&format!(
                "      - traefik.http.routers.{router}.service={router}\n"
            ));
        }
        out.push_str(&format!("    networks:\n      - {NETWORK}\n"));
    }
    out.push_str(&format!("networks:\n  {NETWORK}:\n    external: true\n"));
    out
}

fn gateway_compose(email: &str) -> String {
    format!(
        r#"# Noah's gateway: terminates TLS for every routed service.
# Written by the app; edit it in the app, not here.
services:
  # Traefik only needs to read containers and events, so it talks to this
  # proxy instead of the socket: a compromised Traefik can no longer create,
  # stop or exec anything. The proxy itself still reads the whole socket.
  socket-proxy:
    image: tecnativa/docker-socket-proxy:3.4
    restart: unless-stopped
    environment:
      CONTAINERS: 1
      EVENTS: 1
      INFO: 1
      PING: 1
      VERSION: 1
    volumes:
      - /var/run/docker.sock:/var/run/docker.sock:ro
    networks:
      - {NETWORK}
  traefik:
    image: traefik:v3.8.2
    restart: unless-stopped
    depends_on:
      - socket-proxy
    command:
      - --providers.docker.endpoint=tcp://socket-proxy:2375
      - --providers.docker=true
      - --providers.docker.exposedbydefault=false
      - --entrypoints.web.address=:80
      - --entrypoints.websecure.address=:443
      - --entrypoints.web.http.redirections.entrypoint.to=websecure
      - --entrypoints.web.http.redirections.entrypoint.scheme=https
      - --certificatesresolvers.le.acme.email={email}
      - --certificatesresolvers.le.acme.storage=/acme/acme.json
      - --certificatesresolvers.le.acme.httpchallenge=true
      - --certificatesresolvers.le.acme.httpchallenge.entrypoint=web
    ports:
      - "80:80"
      - "443:443"
    volumes:
      - ./acme:/acme
    networks:
      - {NETWORK}
networks:
  {NETWORK}:
    name: {NETWORK}
"#
    )
}

/// Traefik router names must be unique across containers, and a hostname is
/// globally unique, so the host alone is enough.
fn router(host: &str) -> String {
    let slug: String = host
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("noah-{slug}")
}

fn valid(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.contains('.')
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

/// Compose service names allow dots and underscores too.
fn valid_target(target: &str) -> bool {
    !target.is_empty()
        && !target.starts_with('-')
        && target
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

fn unhex(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks(2) {
        out.push((digit(pair[0])? << 4) | digit(pair[1])?);
    }
    String::from_utf8(out).ok()
}

fn parse_domains(text: &str) -> Vec<Domain> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let host = parts.next()?.trim().to_ascii_lowercase();
            let target = parts.next()?.trim().to_string();
            let port = parts.next()?.trim().parse().ok()?;
            let cert = parts.next().map(|flag| flag.trim() != "0").unwrap_or(true);
            // Written before hostnames could be parked, so an old file has no column here.
            let enabled = parts.next().map(|flag| flag.trim() != "0").unwrap_or(true);
            // Added after the first four columns, so an old file has neither.
            let grpc = parts.next().map(|flag| flag.trim() != "0").unwrap_or(false);
            (!host.is_empty()).then_some(Domain {
                host,
                target,
                port,
                cert,
                enabled,
                grpc,
            })
        })
        .collect()
}

fn parse_scan(stdout: &str) -> Scan {
    let mut services: Vec<ScannedService> = Vec::new();
    let mut dirs: Vec<String> = Vec::new();
    let mut domain_files: Vec<(String, String)> = Vec::new();
    let mut env_files: Vec<(String, String)> = Vec::new();
    let mut db_files: Vec<(String, String)> = Vec::new();
    let mut src_files: Vec<(String, String)> = Vec::new();
    let mut name_files: Vec<(String, String)> = Vec::new();
    let mut pgdog_files: Vec<(String, String)> = Vec::new();
    let mut user_files: Vec<(String, String)> = Vec::new();
    let mut volume_rows: Vec<(String, String, String)> = Vec::new();
    let mut certs: HashMap<String, bool> = HashMap::new();
    let mut containers: Vec<(String, String, String, Option<String>, String, String)> = Vec::new();
    let mut gateway = Gateway {
        installed: false,
        running: false,
    };
    let mut in_ps = false;

    for line in stdout.lines() {
        if line.trim() == "PS" {
            in_ps = true;
            continue;
        }
        if in_ps {
            let mut parts = line.split('\t');
            let (Some(name), Some(state), Some(dir)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            containers.push((
                name.into(),
                state.into(),
                dir.into(),
                parts.next().map(str::to_string),
                parts.next().unwrap_or_default().into(),
                parts.next().unwrap_or_default().into(),
            ));
            continue;
        }
        let mut parts = line.split('\t');
        match parts.next() {
            Some("S") => {
                let (Some(dir), Some(hex)) = (parts.next(), parts.next()) else {
                    continue;
                };
                let Some(compose) = unhex(hex) else {
                    continue;
                };
                let Some(service) = dir.rsplit('/').next() else {
                    continue;
                };
                services.push(ScannedService {
                    service: service.into(),
                    compose,
                    env: String::new(),
                    database: None,
                    pgdog_toml: None,
                    users_toml: None,
                    domains: Vec::new(),
                    containers: Vec::new(),
                    volumes: Vec::new(),
                    source: None,
                    name: None,
                });
                dirs.push(dir.into());
            }
            Some("E") => {
                if let (Some(dir), Some(hex)) = (parts.next(), parts.next()) {
                    env_files.push((dir.into(), hex.into()));
                }
            }
            Some("B") => {
                if let (Some(dir), Some(hex)) = (parts.next(), parts.next()) {
                    db_files.push((dir.into(), hex.into()));
                }
            }
            Some("A") => {
                if let (Some(dir), Some(hex)) = (parts.next(), parts.next()) {
                    src_files.push((dir.into(), hex.into()));
                }
            }
            Some("N") => {
                if let (Some(dir), Some(hex)) = (parts.next(), parts.next()) {
                    name_files.push((dir.into(), hex.into()));
                }
            }
            Some("P") => {
                if let (Some(dir), Some(hex)) = (parts.next(), parts.next()) {
                    pgdog_files.push((dir.into(), hex.into()));
                }
            }
            Some("U") => {
                if let (Some(dir), Some(hex)) = (parts.next(), parts.next()) {
                    user_files.push((dir.into(), hex.into()));
                }
            }
            Some("V") => {
                if let (Some(dir), Some(name), Some(size)) =
                    (parts.next(), parts.next(), parts.next())
                {
                    volume_rows.push((dir.into(), name.into(), size.into()));
                }
            }
            Some("D") => {
                if let (Some(dir), Some(hex)) = (parts.next(), parts.next()) {
                    domain_files.push((dir.into(), hex.into()));
                }
            }
            Some("T") => {
                if let (Some(host), Some(flag)) = (parts.next(), parts.next()) {
                    certs.insert(host.into(), flag.trim() == "1");
                }
            }
            Some("G") => gateway.installed = parts.next().map(str::trim) == Some("1"),
            _ => {}
        }
    }

    for (_, _, dir, ..) in &containers {
        if dir.trim_end_matches('/') == GATEWAY {
            gateway.running = true;
        }
    }
    for (name, state, dir, compose_service, image, since) in containers {
        let Some(svc) = services
            .iter_mut()
            .find(|s| dir.ends_with(&format!("/{}", s.service)))
        else {
            continue;
        };
        svc.containers.push(ScannedContainer {
            name,
            state,
            service: compose_service.filter(|name| !name.is_empty()),
            image,
            since,
        });
    }
    for (dir, hex) in domain_files {
        let (Some(text), Some(index)) = (unhex(&hex), dirs.iter().position(|d| d == &dir)) else {
            continue;
        };
        services[index].domains = parse_domains(&text)
            .into_iter()
            .map(|domain| ScannedDomain {
                tls: domain.cert && certs.get(&domain.host).copied().unwrap_or(false),
                cert: domain.cert,
                host: domain.host,
                target: domain.target,
                port: domain.port,
                enabled: domain.enabled,
                grpc: domain.grpc,
            })
            .collect();
    }
    for (dir, hex) in env_files {
        let (Some(text), Some(index)) = (unhex(&hex), dirs.iter().position(|d| d == &dir)) else {
            continue;
        };
        services[index].env = text;
    }
    for (dir, hex) in db_files {
        let (Some(text), Some(index)) = (unhex(&hex), dirs.iter().position(|d| d == &dir)) else {
            continue;
        };
        services[index].database = Some(text);
    }
    for (dir, hex) in src_files {
        let (Some(text), Some(index)) = (unhex(&hex), dirs.iter().position(|d| d == &dir)) else {
            continue;
        };
        services[index].source = Some(text);
    }
    for (dir, hex) in name_files {
        let (Some(text), Some(index)) = (unhex(&hex), dirs.iter().position(|d| d == &dir)) else {
            continue;
        };
        services[index].name = Some(text.trim().to_string()).filter(|name| !name.is_empty());
    }
    for (dir, hex) in pgdog_files {
        let (Some(text), Some(index)) = (unhex(&hex), dirs.iter().position(|d| d == &dir)) else {
            continue;
        };
        services[index].pgdog_toml = Some(text);
    }
    for (dir, hex) in user_files {
        let (Some(text), Some(index)) = (unhex(&hex), dirs.iter().position(|d| d == &dir)) else {
            continue;
        };
        services[index].users_toml = Some(text);
    }
    for (dir, name, size) in volume_rows {
        let Some(index) = dirs.iter().position(|d| d == &dir) else {
            continue;
        };
        services[index].volumes.push(ScannedVolume { name, size });
    }
    Scan { gateway, services }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPOSE_HEX: &str =
        "73657276696365733a0a20207765623a0a20202020696d6167653a206e67696e780a";
    const DOMAINS: &str = "shop.acme.dev\tweb\t3000\t1\napi.acme.dev\tapi\t8080\t0\n";
    const DOMAINS_HEX: &str =
        "73686f702e61636d652e64657609776562093330303009310a6170692e61636d652e64657609617069093830383009300a";

    #[test]
    fn parse_images_marks_what_a_container_uses() {
        let stdout = "sha256:aaa111\ttiny-ledger/app\tlatest\t92MB\n\
                      sha256:bbb222\t<none>\t<none>\t91MB\n\
                      sha256:ccc333\tpostgres\t16-alpine\t243MB\n\
                      sha256:ddd444\ttraefik\tv3.1\t187MB\n\
                      C\nsha256:aaa111\t/api-1\trunning\t/opt/noah/shop\tapi\n\
                      sha256:ccc333\t/shop-db-1\trunning\t/opt/noah/shop\tdb\n\
                      sha256:ddd444\t/gateway-traefik-1\trunning\t/opt/noah/gateway\ttraefik\n\
                      G\nsha256:ddd444\n";
        let found = parse_images(stdout);
        assert_eq!(found.len(), 4);
        assert_eq!(found[0].id, "sha256:aaa111");
        assert_eq!(found[0].repo, "tiny-ledger/app");
        assert!(!found[0].unused);
        assert_eq!(found[0].used_by.len(), 1);
        assert_eq!(found[0].used_by[0].container, "api-1");
        assert_eq!(found[0].used_by[0].stack, "shop");
        assert_eq!(found[0].used_by[0].service, "api");
        assert!(found[1].unused);
        assert!(found[1].used_by.is_empty());
        assert!(!found[2].unused);
        assert_eq!(found[2].used_by[0].container, "shop-db-1");
        assert!(found[3].gateway);
        assert!(!found[0].gateway);
    }

    #[test]
    fn parses_scan_output() {
        let stdout = format!(
            "G\t1\nS\t/opt/noah/web\t{COMPOSE_HEX}\nD\t/opt/noah/web\t{DOMAINS_HEX}\nT\tshop.acme.dev\t1\nT\tapi.acme.dev\t0\nPS\nweb-1\trunning\t/opt/noah/web\tweb\tnginx:1.27\t2 days ago\ngateway-traefik-1\trunning\t/opt/noah/gateway\ttraefik\ttraefik:v3\t3 weeks ago\nother-1\trunning\t/somewhere/else\tother\tbusybox\t1 hour ago\n"
        );
        let found = parse_scan(&stdout);
        assert!(found.gateway.installed);
        assert!(found.gateway.running);
        assert_eq!(found.services.len(), 1);
        let service = &found.services[0];
        assert_eq!(service.service, "web");
        assert!(service.compose.starts_with("services:"));
        assert_eq!(service.containers.len(), 1);
        assert_eq!(service.containers[0].state, "running");
        assert_eq!(service.containers[0].service.as_deref(), Some("web"));
        assert_eq!(service.containers[0].image, "nginx:1.27");
        assert_eq!(service.containers[0].since, "2 days ago");
        assert_eq!(service.domains.len(), 2);
        assert_eq!(service.domains[0].target, "web");
        assert_eq!(service.domains[1].port, 8080);
        assert!(service.domains[0].cert);
        assert!(!service.domains[1].cert);
        assert!(service.domains[0].tls);
        assert!(!service.domains[1].tls);
    }

    #[test]
    fn sums_a_stacks_containers() {
        let rows = parse_stats(
            "S\tweb\n0.50%\t1.20%\t1.5kB / 2.0kB\n1.50%\t2.00%\t0B / 1.0kB\nS\tbad name\n1.00%\t1.00%\t0B / 0B\nS\tdb\n2.00%\t3.00%\t0B / 0B\n",
        );
        // The bogus directory is dropped, so `db` keeps its own row.
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, "web");
        assert_eq!(rows[0].1.cpu, 2.0);
        assert!((rows[0].1.mem - 3.2).abs() < 1e-9);
        assert_eq!(rows[0].1.net_rx, 1_500);
        assert_eq!(rows[0].1.net_tx, 3_000);
        assert_eq!(rows[1].0, "db");
        assert_eq!(rows[1].1.cpu, 2.0);
    }

    #[test]
    fn reads_docker_sizes() {
        assert_eq!(size("0B"), 0);
        assert_eq!(size("1.5kB"), 1_500);
        assert_eq!(size("2.5MiB"), 2_621_440);
        assert_eq!(size("1GiB"), 1_073_741_824);
        // A container that has not reported yet must not sink the row.
        assert_eq!(percent("--"), 0.0);
        assert_eq!(percent("12.50%"), 12.5);
    }

    #[test]
    fn override_groups_domains_by_compose_service() {
        let domains = parse_domains(DOMAINS);
        let stack = vec!["web".to_string(), "api".to_string()];
        let yaml = override_file(&domains, &stack);
        assert!(yaml.contains("  \"web\":\n"));
        assert!(yaml.contains("Host(`shop.acme.dev`)"));
        assert!(
            yaml.contains("traefik.http.services.noah-shop-acme-dev.loadbalancer.server.port=3000")
        );
        assert!(yaml.contains("traefik.docker.network=noah"));
        assert!(yaml.contains("networks:\n  noah:\n    external: true"));
        // one services entry per target, not per domain
        assert_eq!(yaml.matches("    labels:\n").count(), 2);
        // every service joins the gateway network so the stack still resolves itself
        assert_eq!(yaml.matches("    networks:\n      - noah\n").count(), 2);
        // DOMAINS: shop.acme.dev has cert=1, api.acme.dev has cert=0
        assert!(yaml.contains("noah-api-acme-dev.entrypoints=web\n"));
        assert!(!yaml.contains("noah-api-acme-dev.tls.certresolver"));
        assert!(yaml.contains("noah-shop-acme-dev.entrypoints=websecure\n"));
        assert!(yaml.contains("noah-shop-acme-dev.tls.certresolver=le\n"));
        // Two hostnames on one container leave Traefik unable to guess a backend,
        // so every router has to say which service it goes to.
        assert!(
            yaml.contains("traefik.http.routers.noah-shop-acme-dev.service=noah-shop-acme-dev\n")
        );
        assert!(yaml.contains("traefik.http.routers.noah-api-acme-dev.service=noah-api-acme-dev\n"));
        let routers = yaml.matches(".service=noah-").count();
        assert_eq!(routers, yaml.matches(".loadbalancer.server.port=").count());
    }

    #[test]
    fn grpc_hostnames_speak_h2c_to_their_backend() {
        let domains =
            parse_domains("studio.acme.dev\tapi\t7700\t1\t1\t1\napi.acme.dev\tapi\t8000\t1\n");
        assert!(domains[0].grpc);
        assert!(!domains[1].grpc);
        let yaml = override_file(&domains, &["api".to_string()]);
        assert!(yaml.contains(
            "traefik.http.services.noah-studio-acme-dev.loadbalancer.server.scheme=h2c\n"
        ));
        // The REST hostname on the same container keeps Traefik's default http scheme.
        assert_eq!(yaml.matches(".loadbalancer.server.scheme=h2c").count(), 1);
        // The flag survives the round trip to the host.
        let script = save_domains_script("api", &domains, &["api".to_string()]).unwrap();
        assert!(script.contains("studio.acme.dev\tapi\t7700\t1\t1\t1"));
        assert!(script.contains("api.acme.dev\tapi\t8000\t1\t1\t0"));
    }

    #[test]
    fn domains_must_target_a_service_in_the_stack() {
        let domains = parse_domains(DOMAINS);
        assert!(save_domains_script("web", &domains, &["web".to_string()]).is_err());
        assert!(save_domains_script("web", &domains, &[]).is_err());
        assert!(
            save_domains_script("web", &domains, &["web".to_string(), "../x".to_string()]).is_err()
        );
    }

    #[test]
    fn rejects_names_that_could_escape_the_directory() {
        assert!(!valid("../etc"));
        assert!(!valid("Upper"));
        assert!(!valid("has space"));
        assert!(!valid("-leading"));
        assert!(valid("acme-web"));
    }

    #[test]
    fn the_gateway_reads_docker_through_a_proxy_and_keeps_acme_json_private() {
        let script = gateway_script("ops@example.com").unwrap();
        assert!(script.contains("image: tecnativa/docker-socket-proxy:3.4"));
        assert!(script.contains("--providers.docker.endpoint=tcp://socket-proxy:2375"));
        assert!(script.contains("image: traefik:v3.8.2"));
        // The socket lives in the proxy only; Traefik itself never sees it.
        assert_eq!(
            script
                .matches("/var/run/docker.sock:/var/run/docker.sock:ro")
                .count(),
            1
        );
        assert!(script.contains("chmod 600 '/opt/noah/gateway/acme/acme.json'"));
        assert!(script.contains("|| install -m 600 /dev/null '/opt/noah/gateway/acme/acme.json'"));
    }

    #[test]
    fn domain_script_writes_the_real_paths() {
        let stack = vec!["web".to_string(), "api".to_string()];
        let script = save_domains_script("web", &parse_domains(DOMAINS), &stack).unwrap();
        assert!(script.contains("cat > /opt/noah/web/domains <<"));
        assert!(script.contains("cat > /opt/noah/web/compose.override.yml <<"));
        assert!(script.contains("cd '/opt/noah/web' && docker compose up -d"));
        // a broken path would not be quoted by the ssh layer
        assert!(!script.contains("{dir}"));
        assert!(!script.contains("{path}"));
    }

    #[test]
    fn compose_edits_are_validated_before_the_old_file_is_replaced() {
        let script = compose_script("web", "services:\n  web:\n    image: nginx\n").unwrap();
        assert!(script.contains("cat > .noah-compose-check.yml"));
        let check = script.find("config --quiet").unwrap();
        let replace = script
            .find("mv .noah-compose-check.yml compose.yml")
            .unwrap();
        let up = script
            .find("cd '/opt/noah/web' && docker compose up -d --remove-orphans")
            .unwrap();
        assert!(check < replace && replace < up);
        assert!(compose_script("Web", "services: {}").is_err());
        assert!(compose_script("web", "  ").is_err());
    }

    #[test]
    fn creating_a_service_makes_the_directory_only() {
        let script = create_script("web").unwrap();
        assert!(script.contains("mkdir -p '/opt/noah/web'"));
        assert!(!script.contains("compose.yml"));
        assert!(create_script("gateway").is_err());
        assert!(create_script("Web").is_err());
    }

    #[test]
    fn stack_is_read_from_compose_not_from_the_ui() {
        assert!(stack_script("web")
            .unwrap()
            .contains("docker compose -f compose.yml config --services"));
        assert!(stack_script("../etc").is_err());
        assert!(valid_target("postgres-data"));
        assert!(!valid_target("has space"));
        assert!(!valid_target("../etc"));
    }

    #[test]
    fn log_script_quotes_the_directory_and_clamps_the_tail() {
        let script = logs_script("web", 200, None, false).unwrap();
        assert!(
            script.starts_with("cd '/opt/noah/web' && docker compose logs --tail 200 --no-color")
        );
        assert!(logs_script("web", 0, None, false)
            .unwrap()
            .contains("--tail 1 "));
        assert!(logs_script("web", 99_999, None, false)
            .unwrap()
            .contains("--tail 5000 "));
        assert!(logs_script("../etc", 10, None, false).is_err());
    }

    #[test]
    fn log_script_follows_or_narrows_to_one_compose_service() {
        let follow = logs_script("web", 200, None, true).unwrap();
        assert!(follow.contains("docker compose logs --follow --tail 200 --no-color 2>&1"));
        let target = logs_script("web", 200, Some("postgres-data"), false).unwrap();
        assert!(target.contains("--no-color postgres-data 2>&1"));
        assert!(logs_script("web", 200, Some("../etc"), false).is_err());
    }

    #[test]
    fn delete_stops_the_stack_before_removing_the_directory() {
        let script = delete_script("web", true, false, false).unwrap();
        let down = script
            .find("docker compose down --remove-orphans --volumes")
            .unwrap();
        assert!(down < script.find("rm -rf '/opt/noah/web'").unwrap());
        // A failed `down` must leave the directory where the app can still see it.
        assert!(!script.contains("|| true"));
        assert!(script.contains("exit 6"));
        assert!(script.find("exit 6").unwrap() < script.find("rm -rf").unwrap());
        // A directory with no compose file is safe to remove.
        assert!(script.contains("if [ -f '/opt/noah/web/compose.yml' ]"));
    }

    #[test]
    fn delete_refuses_the_gateway_and_passes_the_flags() {
        assert!(delete_script("gateway", false, false, false).is_err());
        let script = delete_script("web", false, true, false).unwrap();
        assert!(script.contains("docker compose down --remove-orphans --rmi all"));
    }

    #[test]
    fn force_delete_only_removes_the_files() {
        let script = delete_script("web", true, true, true).unwrap();
        assert!(!script.contains("docker compose down"));
        assert!(script.contains("rm -rf '/opt/noah/web'"));
    }

    #[test]
    fn remove_targets_one_service_and_leaves_the_files() {
        let script = remove_containers_script("web", "api", false, false).unwrap();
        assert!(script.contains("docker compose rm -sf 'api'"));
        assert!(
            !script.contains("rm -rf"),
            "the compose directory must survive"
        );
        assert!(!script.contains("docker rmi"));
        let all = remove_containers_script("web", "api", true, true).unwrap();
        assert!(all.contains("docker compose rm -sfv 'api'"));
        assert!(all.contains("docker rmi"));
        // The tags are read before the containers that carry them are gone.
        assert!(all.find("docker inspect").unwrap() < all.find("docker compose rm").unwrap());
    }

    #[test]
    fn remove_refuses_the_gateway_and_bad_targets() {
        assert!(remove_containers_script("gateway", "web", false, false).is_err());
        assert!(remove_containers_script("web", "../etc", false, false).is_err());
        assert!(remove_containers_script("Web", "web", false, false).is_err());
    }

    #[test]
    fn missing_external_network_points_at_compose_file() {
        let stderr = "network dokploy-network declared as external, but could not be found";
        let message = explain(stderr);
        assert!(message.starts_with(stderr));
        assert!(message.contains("`dokploy-network` is marked `external: true`"));
        assert_eq!(explain("some other failure"), "some other failure");
    }

    #[test]
    fn generated_scripts_are_valid_shell() {
        let scripts = [
            save_domains_script(
                "web",
                &parse_domains(DOMAINS),
                &["web".to_string(), "api".to_string()],
            )
            .unwrap(),
            gateway_script("ops@acme.dev").unwrap(),
            compose_script("web", "services:\n  web:\n    image: nginx\n").unwrap(),
            env_script("web", "TOKEN=abc\nDB=postgres://x\n").unwrap(),
            env_script("web", "").unwrap(),
            files_script(
                "web",
                &[
                    ("database".into(), r#"{"engineId":"postgres"}"#.into()),
                    ("name".into(), "Noah Server".into()),
                    ("pgdog.toml".into(), "[general]\nport = 6432\n".into()),
                ],
            )
            .unwrap(),
            allow_script(6432, &["203.0.113.7".into(), "2001:db8::/32".into()]).unwrap(),
            remove_containers_script("web", "api", true, true).unwrap(),
            remove_containers_script("web", "api", false, false).unwrap(),
            SCAN.to_string(),
        ];
        for script in scripts {
            let parsed = std::process::Command::new("sh")
                .args(["-n", "-c", &script])
                .status()
                .expect("sh -n");
            assert!(parsed.success(), "invalid shell:\n{script}");
        }
    }

    #[test]
    fn env_is_written_0600_and_removed_when_empty() {
        let script = env_script("web", "TOKEN=abc\n").unwrap();
        assert!(script.contains("cat > /opt/noah/web/.env <<'NOAH_EOF_"));
        assert!(script.contains("chmod 600 '/opt/noah/web/.env'"));
        // Created 0600 from the first byte, not chmod'ed afterwards.
        let env = script.find("umask 077").unwrap();
        assert!(
            env < script
                .find("cat > /opt/noah/web/.env <<'NOAH_EOF_")
                .unwrap()
        );
        assert!(!script.contains("rm -f '/opt/noah/web/.env'"));

        let cleared = env_script("web", "  \n").unwrap();
        assert!(cleared.contains("rm -f '/opt/noah/web/.env'"));
        assert!(!cleared.contains("cat > /opt/noah/web/.env"));
    }

    #[test]
    fn env_never_leaves_the_stacks_own_directory() {
        // The service name alone picks the file, so stack A can never read stack B's.
        let a = env_script("shop", "TOKEN=abc\n").unwrap();
        assert!(a.contains("/opt/noah/shop/.env"));
        assert!(!a.contains("/opt/noah/blog"));

        // A name that could climb out of the directory is refused outright.
        assert!(env_script("shop/../blog", "TOKEN=abc\n").is_err());
        assert!(env_script("../blog", "TOKEN=abc\n").is_err());
    }

    #[test]
    fn parses_env_from_scan() {
        // "A=1\nB=2\n" as hex, same encoding the scan uses.
        let hex = "413d310a423d320a";
        let stdout = format!("S\t/opt/noah/web\t{COMPOSE_HEX}\nE\t/opt/noah/web\t{hex}\nPS\n");
        let found = parse_scan(&stdout);
        assert_eq!(found.services[0].env, "A=1\nB=2\n");
    }

    #[test]
    fn firewall_rules_take_addresses_only() {
        assert!(valid_address("203.0.113.7"));
        assert!(valid_address("2001:db8::/32"));
        assert!(valid_address("10.0.0.0/8"));
        assert!(!valid_address(""));
        assert!(!valid_address("anywhere"));
        assert!(!valid_address("1.2.3.4; rm -rf /"));
        assert!(!valid_address("$(id)"));
        assert!(allow_script(5432, &[]).is_err());
        assert!(allow_script(5432, &["anywhere".into()]).is_err());
        let script = allow_script(5432, &["203.0.113.7".into()]).unwrap();
        assert!(script.contains("ufw allow from 203.0.113.7 to any port 5432 proto tcp"));
        // A rule that cannot be enforced is reported, never assumed.
        assert!(script.contains("STATUS\\t%s"));
        assert!(script.contains("[ \"$status\" = active ] || exit 0"));
    }

    #[test]
    fn scan_takes_volumes_by_project_prefix() {
        // "$dir_" is the shell variable dir_, not the directory plus an underscore:
        // it expands to nothing, "^" then matches every volume on the host and
        // every stack lists every volume. The prefix is the directory's basename,
        // because compose names a volume after its project, not its path.
        assert!(SCAN.contains("-v p=\"${dir##*/}_\""));
    }

    #[test]
    fn parses_volumes_from_the_scan() {
        let stdout = format!(
            "S\t/opt/noah/shop\t{COMPOSE_HEX}\n\
             V\t/opt/noah/shop\tapp-data\t45.2MB\n\
             V\t/opt/noah/shop\tcache\t0B\n\
             S\t/opt/noah/web\t{COMPOSE_HEX}\n\
             V\t/opt/noah/ops\telsewhere\t1GB\nPS\n"
        );
        let scan = parse_scan(&stdout);
        assert_eq!(scan.services[0].volumes.len(), 2);
        assert_eq!(scan.services[0].volumes[0].name, "app-data");
        assert_eq!(scan.services[0].volumes[0].size, "45.2MB");
        // A volume whose directory is not a scanned stack is dropped, not attached.
        assert!(scan.services[1].volumes.is_empty());
    }

    #[test]
    fn parses_the_database_marker_from_scan() {
        // {"engineId":"postgres","version":"16"} in the same hex the scan uses.
        let hex = "7b22656e67696e654964223a22706f737467726573222c2276657273696f6e223a223136227d";
        let stdout = format!("S\t/opt/noah/web\t{COMPOSE_HEX}\nB\t/opt/noah/web\t{hex}\nPS\n");
        assert_eq!(
            parse_scan(&stdout).services[0].database.as_deref(),
            Some(r#"{"engineId":"postgres","version":"16"}"#)
        );
        // No marker file: a plain stack, not a database with nothing known about it.
        let plain = format!("S\t/opt/noah/web\t{COMPOSE_HEX}\nPS\n");
        assert!(parse_scan(&plain).services[0].database.is_none());
    }

    #[test]
    fn parses_the_name_marker_from_scan() {
        // "Noah Server" in the same hex the scan uses.
        let hex = "4e6f616820536572766572";
        let stdout = format!("S\t/opt/noah/web\t{COMPOSE_HEX}\nN\t/opt/noah/web\t{hex}\nPS\n");
        let scan = parse_scan(&stdout);
        assert_eq!(scan.services[0].name.as_deref(), Some("Noah Server"));
        let plain = format!("S\t/opt/noah/web\t{COMPOSE_HEX}\nPS\n");
        assert!(parse_scan(&plain).services[0].name.is_none());
    }

    #[test]
    fn parses_pgdog_config_from_scan() {
        // "port = 6432\n" as hex.
        let hex = "706f7274203d20363433320a";
        let stdout = format!(
            "S\t/opt/noah/web\t{COMPOSE_HEX}\nP\t/opt/noah/web\t{hex}\nU\t/opt/noah/web\t{hex}\nPS\n"
        );
        let scan = parse_scan(&stdout);
        assert_eq!(
            scan.services[0].pgdog_toml.as_deref(),
            Some("port = 6432\n")
        );
        assert_eq!(
            scan.services[0].users_toml.as_deref(),
            Some("port = 6432\n")
        );
        let plain = format!("S\t/opt/noah/web\t{COMPOSE_HEX}\nPS\n");
        assert!(parse_scan(&plain).services[0].pgdog_toml.is_none());
    }

    #[test]
    fn generated_service_files_stay_in_their_directory() {
        let files = vec![
            (
                "database".to_string(),
                r#"{"engineId":"postgres"}"#.to_string(),
            ),
            (
                "users.toml".to_string(),
                "[[users]]\nname = \"app\"\n".to_string(),
            ),
            ("name".to_string(), "  Noah Server  ".to_string()),
        ];
        let script = files_script("shop", &files).unwrap();
        assert!(script.contains("cat > /opt/noah/shop/database <<'NOAH_EOF_"));
        assert!(script.contains("cat > /opt/noah/shop/users.toml <<'NOAH_EOF_"));
        let name = script.find("cat > /opt/noah/shop/name").unwrap();
        assert!(script[name..].contains("\nNoah Server\nNOAH_EOF_"));
        // Config only: applying the stack stays the caller's separate step.
        assert!(!script.contains("docker compose"));
        // A service can only write the files the app itself owns.
        assert!(files_script("shop", &[("compose.yml".into(), "services: {}".into())]).is_err());
        assert!(files_script("shop", &[("../blog/users.toml".into(), "x".into())]).is_err());
        assert!(files_script("shop", &[]).is_err());
        assert!(files_script("../blog", &files).is_err());
        // The marker is read back as JSON, so half a file is refused.
        assert!(files_script("shop", &[("database".into(), "{".into())]).is_err());
        assert!(files_script("shop", &[("name".into(), "  ".into())]).is_err());
        assert!(files_script("shop", &[("name".into(), "a\nb".into())]).is_err());
        assert!(files_script("shop", &[("name".into(), "x".repeat(81))]).is_err());
    }

    #[test]
    fn gateway_uses_the_given_email_and_own_network() {
        let yaml = gateway_compose("ops@acme.dev");
        assert!(yaml.contains("--certificatesresolvers.le.acme.email=ops@acme.dev"));
        assert!(yaml.contains("--certificatesresolvers.le.acme.storage=/acme/acme.json"));
        assert!(yaml.contains("- \"443:443\""));
        assert!(yaml.contains("name: noah"));
    }

    #[test]
    fn validates_hostnames_and_targets() {
        assert!(valid_host("shop.acme.dev"));
        assert!(!valid_host("acme"));
        assert!(!valid_host("Shop.Acme.dev"));
        assert!(!valid_host("-bad.acme.dev"));
        assert!(!valid_host("shop..acme.dev"));
        assert!(valid_target("web"));
        assert!(valid_target("db_1"));
        assert!(!valid_target("web;rm -rf"));
        assert!(!valid_target(""));
    }

    #[test]
    fn rejects_domains_that_cannot_be_routed() {
        let bad = [
            Domain {
                host: "acme".into(),
                target: "web".into(),
                port: 3000,
                cert: true,
                enabled: true,
                grpc: false,
            },
            Domain {
                host: "a.acme.dev".into(),
                target: "web\nx".into(),
                port: 3000,
                cert: false,
                enabled: true,
                grpc: false,
            },
        ];
        assert!(bad.iter().map(|d| valid_host(&d.host)).any(|ok| !ok));
        assert!(!valid_target(&bad[1].target));
    }

    #[test]
    fn parked_hostnames_keep_their_row_and_write_no_labels() {
        let parked = parse_domains("shop.acme.dev\tweb\t3000\t1\t0\n");
        assert!(!parked[0].enabled);
        // the service keeps its place on the gateway network, but answers for nothing
        let yaml = override_file(&parked, &["web".to_string()]);
        assert!(yaml.contains("  \"web\":\n"));
        assert!(!yaml.contains("Host(`shop.acme.dev`)"));
        assert!(!yaml.contains("noah-shop-acme-dev"));
        // and the row survives the round trip
        let script = save_domains_script("web", &parked, &["web".to_string()]).unwrap();
        assert!(script.contains("shop.acme.dev\tweb\t3000\t1\t0"));
    }

    #[test]
    fn a_parked_hostname_may_outlive_its_service() {
        // web is gone from compose.yml, but the row is kept on purpose
        let parked = parse_domains("shop.acme.dev\tweb\t3000\t1\t0\n");
        assert!(save_domains_script("web", &parked, &["db".to_string()]).is_ok());
        // switching it back on while the service is still missing is refused
        let live = parse_domains("shop.acme.dev\tweb\t3000\t1\t1\n");
        assert!(save_domains_script("web", &live, &["db".to_string()]).is_err());
        // a file written before this column existed stays enabled
        assert!(parse_domains(DOMAINS).iter().all(|d| d.enabled));
    }

    #[test]
    fn removing_containers_stops_when_a_hostname_is_routed_here() {
        let script = remove_containers_script("web", "api", false, false).unwrap();
        let guard = script.find("awk -F'\\t'").unwrap();
        assert!(guard < script.find("docker compose rm").unwrap());
        assert!(script.contains("$2==t && ($5==\"\" || $5==\"1\")"));
        assert!(script.contains("disable that hostname in the Domains tab first"));
    }

    #[test]
    fn compose_save_prunes_the_override_to_the_new_stack() {
        let script = compose_script("web", "services:\n  db:\n    image: postgres\n").unwrap();
        assert!(script.contains("config --services 2>/dev/null | tr -d '\\r' > .noah-stack.txt"));
        // the outgoing file is kept before it is replaced
        let backup = script.find("cp compose.yml compose.yml.bak").unwrap();
        assert!(
            backup
                < script
                    .find("mv .noah-compose-check.yml compose.yml")
                    .unwrap()
        );
        // an enabled hostname whose service just left is refused before the write
        let strand = script.find("still routed to").unwrap();
        assert!(
            strand
                < script
                    .find("mv .noah-compose-check.yml compose.yml")
                    .unwrap()
        );
        assert!(script.contains("disable it in the Domains tab first"));
        assert!(script.contains("awk 'NR==FNR{keep[$0]=1;next}"));
        assert!(script.contains("[ -f compose.override.yml ]"));
    }

    #[test]
    fn services_are_read_past_compose_warnings() {
        let stdout = "time=\"2024-01-01\" level=warning msg=\"version is obsolete\"\nWARN something\ndb\napi\n\n";
        assert_eq!(parsed_services(stdout), ["db", "api"]);
        assert!(parsed_services("").is_empty());
    }
}
