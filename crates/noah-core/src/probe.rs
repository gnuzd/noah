use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// One read-only pass over the host. Everything the app needs to decide whether
/// a server can host Noah: OS, docker, free ports, disk, and whether the engine
/// is already installed.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Probe {
    pub os: String,
    pub kernel: String,
    pub arch: String,
    pub docker: Option<String>,
    pub compose: Option<String>,
    pub ports: Ports,
    pub disk_free: String,
    pub mem_total: String,
    pub engine: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Ports {
    pub http: bool,
    pub https: bool,
}

/// POSIX sh + coreutils only: runs the same way on the VPS (over ssh) and on the
/// dev machine (via `noah-engine probe`), so there is nothing extra to install.
pub const PROBE_SCRIPT: &str = r#"
has() { command -v "$1" >/dev/null 2>&1; }
in_use() { if has ss; then ss -ltn "sport = :$1" 2>/dev/null | grep -q LISTEN; else return 1; fi; }
json_str() { printf '"%s"' "$(printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g')"; }
opt() { if [ -n "$1" ]; then json_str "$1"; else printf 'null'; fi; }

os=$( (. /etc/os-release 2>/dev/null && printf '%s' "${PRETTY_NAME:-${ID:-unknown}}") || uname -s )
kernel=$(uname -r)
arch=$(uname -m)
docker=$(docker version --format '{{.Server.Version}}' 2>/dev/null || true)
compose=$(docker compose version --short 2>/dev/null || true)
engine=$(noah-engine --version 2>/dev/null || true)
http=false; https=false
in_use 80 && http=true
in_use 443 && https=true
disk=$(df -h / 2>/dev/null | awk 'NR==2 {print $4}' || echo '?')
mem=$(awk '/MemTotal/ {printf "%.0fG", $2/1024/1024}' /proc/meminfo 2>/dev/null || echo '?')

printf '{"os":%s,"kernel":%s,"arch":%s,"docker":%s,"compose":%s,"ports":{"http":%s,"https":%s},"disk_free":%s,"mem_total":%s,"engine":%s}' \
"$(json_str "$os")" "$(json_str "$kernel")" "$(json_str "$arch")" "$(opt "$docker")" "$(opt "$compose")" \
"$http" "$https" "$(json_str "$disk")" "$(json_str "$mem")" "$(opt "$engine")"
"#;

pub fn parse(stdout: &str) -> Result<Probe> {
    let trimmed = stdout.trim();
    let start = trimmed.find('{').context("probe returned no JSON")?;
    serde_json::from_str(&trimmed[start..])
        .with_context(|| format!("parsing probe output: {stdout}"))
}

/// True when the host can host projects: docker present and both web ports free.
pub fn is_ready(probe: &Probe) -> Result<()> {
    if probe.docker.is_none() {
        bail!("docker is not installed");
    }
    if probe.ports.http || probe.ports.https {
        bail!("ports 80/443 are already in use");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_on_this_machine() {
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(PROBE_SCRIPT)
            .output()
            .unwrap();
        let probe = parse(&String::from_utf8_lossy(&out.stdout)).unwrap();
        assert!(!probe.os.is_empty());
        assert!(!probe.arch.is_empty());
    }

    #[test]
    fn rejects_servers_missing_docker() {
        let probe = Probe {
            docker: None,
            ..Default::default()
        };
        assert!(is_ready(&probe).is_err());
    }
}
