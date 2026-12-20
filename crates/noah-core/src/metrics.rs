use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// One sample of the host's vitals. Sizes are in bytes, `uptime` in seconds.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all(serialize = "camelCase"))]
pub struct Metrics {
    /// Busy share of all cores over the sampling window, 0-100.
    pub cpu: f64,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disk_used: u64,
    pub disk_total: u64,
    pub load: f64,
    pub uptime: u64,
    pub cores: u32,
    /// Bytes per second over the one-second window the probe already sleeps.
    pub net_rx: u64,
    pub net_tx: u64,
}

/// Reads /proc twice, one second apart, so `cpu` is a real delta instead of
/// whatever `top` happens to print first. Costs one second per call.
pub const METRICS_SCRIPT: &str = r#"
read_cpu() { awk '/^cpu /{printf "%d %d", $2+$3+$4+$5+$6+$7+$8+$9, $5+$6}' /proc/stat; }
idle_of() { printf '%s' "${1#* }"; }
total_of() { printf '%s' "${1%% *}"; }
# Loopback would count every local call and bury real traffic.
net_of() { awk '/^ *[a-z][^ ]*:/ && !/^ *lo:/ { sub(/^ +/, ""); split($0, f, /[: ]+/); rx += f[2]; tx += f[10] } END { print rx+0, tx+0 }' /proc/net/dev; }

a=$(read_cpu)
na=$(net_of)
sleep 1
b=$(read_cpu)
nb=$(net_of)
dt=$(( $(total_of "$b") - $(total_of "$a") ))
di=$(( $(idle_of "$b") - $(idle_of "$a") ))
cpu=$(awk -v dt="$dt" -v di="$di" 'BEGIN { if (dt > 0) printf "%.1f", 100 * (1 - di / dt); else printf "0.0" }')
set -- $na; rx_a=$1; tx_a=$2
set -- $nb; net_rx=$(( $1 - rx_a )); net_tx=$(( $2 - tx_a ))
# Counters reset when an interface is recreated; a negative rate is noise, not data.
[ "$net_rx" -ge 0 ] || net_rx=0
[ "$net_tx" -ge 0 ] || net_tx=0

mem_total=$(awk '/MemTotal/{print $2}' /proc/meminfo)
mem_avail=$(awk '/MemAvailable/{print $2}' /proc/meminfo)
set -- $(df -Pk / | awk 'NR==2{print $2, $3}')
disk_total=$(( $1 * 1024 ))
disk_used=$(( $2 * 1024 ))
load=$(cut -d' ' -f1 /proc/loadavg)
uptime=$(cut -d. -f1 /proc/uptime)
cores=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN)

printf '{"cpu":%s,"mem_used":%s,"mem_total":%s,"disk_used":%s,"disk_total":%s,"load":%s,"uptime":%s,"cores":%s,"net_rx":%s,"net_tx":%s}\n' \
"$cpu" "$(( mem_total * 1024 - mem_avail * 1024 ))" "$(( mem_total * 1024 ))" \
"$disk_used" "$disk_total" "$load" "$uptime" "${cores:-1}" "$net_rx" "$net_tx"
"#;

pub fn parse(stdout: &str) -> Result<Metrics> {
    let trimmed = stdout.trim();
    let start = trimmed.find('{').context("metrics returned no JSON")?;
    serde_json::from_str(&trimmed[start..]).with_context(|| format!("parsing metrics: {stdout}"))
}

pub fn collect(server: &crate::store::Server) -> Result<Metrics> {
    let out = crate::ssh::run(server, METRICS_SCRIPT)?;
    if !out.ok() {
        bail!("reading metrics: {}", out.stderr.trim());
    }
    parse(&out.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_sample() {
        let metrics = parse(
            r#"{"cpu":12.5,"mem_used":1000,"mem_total":4000,"disk_used":10,"disk_total":100,"load":0.4,"uptime":999,"cores":8,"net_rx":2048,"net_tx":512}"#,
        )
        .unwrap();
        assert_eq!(metrics.cpu, 12.5);
        assert_eq!(metrics.cores, 8);
        assert_eq!(metrics.mem_total, 4000);
        assert_eq!(metrics.net_rx, 2048);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse("ssh: connect to host vps port 22: refused").is_err());
    }

    /// The script is plain sh + awk over /proc, so it only runs on Linux.
    #[test]
    #[cfg(target_os = "linux")]
    fn script_reports_plausible_numbers() {
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(METRICS_SCRIPT)
            .output()
            .unwrap();
        let metrics = parse(&String::from_utf8_lossy(&out.stdout)).unwrap();
        assert!(metrics.cores >= 1);
        assert!(metrics.mem_total > 0 && metrics.mem_used <= metrics.mem_total);
        assert!(metrics.disk_total > 0 && metrics.disk_used <= metrics.disk_total);
        assert!((0.0..=100.0).contains(&metrics.cpu));
    }
}
