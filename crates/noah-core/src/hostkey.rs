use crate::store::Server;
use anyhow::{bail, Context, Result};
use std::io::Write;
use std::process::{Command, Stdio};

/// The host key the server presents, plus whether it is already pinned in
/// `~/.ssh/known_hosts`.
#[derive(Debug, Clone, serde::Serialize)]
pub struct HostKey {
    /// e.g. `SHA256:abc…` — `None` when the host did not answer.
    pub fingerprint: Option<String>,
    pub key_type: Option<String>,
    pub known: bool,
}

fn target(server: &Server) -> String {
    if server.port == 22 {
        server.host.clone()
    } else {
        format!("[{}]:{}", server.host, server.port)
    }
}

/// Strongest first: ssh negotiates the best type both sides offer, so pin the
/// same key it will use.
const KEY_TYPES: [&str; 3] = ["ssh-ed25519", "ecdsa-sha2-nistp256", "ssh-rsa"];

fn known_hosts() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    std::path::Path::new(&home).join(".ssh").join("known_hosts")
}

pub fn is_known(server: &Server) -> bool {
    Command::new("ssh-keygen")
        .args(["-F", &target(server), "-f"])
        .arg(known_hosts())
        .output()
        .map(|out| out.status.success() && !out.stdout.is_empty())
        .unwrap_or(false)
}

/// Asks the host for its key. Deliberately ignores `known_hosts`, so the
/// fingerprint shown in the UI is what the server presents *now*.
fn scan(server: &Server) -> Result<String> {
    server.validate()?;
    let out = Command::new("ssh-keyscan")
        .args([
            "-T",
            "5",
            "-t",
            "ed25519,ecdsa,rsa",
            "-p",
            &server.port.to_string(),
        ])
        // `--`: a host that starts with `-` must stay a destination, not an option.
        .arg("--")
        .arg(&server.host)
        .stderr(Stdio::null())
        .output()
        .context("running ssh-keyscan")?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut lines: Vec<String> = stdout
        .lines()
        .filter(|line| !line.starts_with('#') && line.split_whitespace().count() >= 3)
        .map(str::to_string)
        .collect();
    lines.sort_by_key(|line| {
        KEY_TYPES
            .iter()
            .position(|kind| line.split_whitespace().nth(1) == Some(*kind))
            .unwrap_or(KEY_TYPES.len())
    });
    lines
        .into_iter()
        .next()
        .with_context(|| format!("no host key from {}:{}", server.host, server.port))
}

pub fn fingerprint(server: &Server) -> HostKey {
    let known = is_known(server);
    match scan(server) {
        Ok(line) => {
            let key_type = line.split_whitespace().nth(1).map(str::to_string);
            HostKey {
                fingerprint: fingerprint_of(&line),
                key_type,
                known,
            }
        }
        Err(_) => HostKey {
            fingerprint: None,
            key_type: None,
            known,
        },
    }
}

/// `ssh-keygen -lf -` parses the same line `ssh-keyscan` printed.
fn fingerprint_of(key_line: &str) -> Option<String> {
    let mut child = Command::new("ssh-keygen")
        .args(["-l", "-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    child
        .stdin
        .take()?
        .write_all(format!("{key_line}\n").as_bytes())
        .ok()?;
    let out = child.wait_with_output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace().nth(1).map(str::to_string)
}

/// Pins the key the host presents now, but only if it still matches the
/// fingerprint `fingerprint()` showed the user. The scan here is a second
/// connection: comparing the two pins what was confirmed, not what answered.
pub fn trust(server: &Server, expected_fingerprint: &str) -> Result<()> {
    // Already pinned: appending again would only add a duplicate line.
    if is_known(server) {
        return Ok(());
    }
    let entry = entry_for(server, &scan(server)?, expected_fingerprint)?;
    let path = known_hosts();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    writeln!(file, "{entry}")?;
    Ok(())
}

/// The `known_hosts` line for `key_line`, refused unless it is the fingerprint
/// the user confirmed.
fn entry_for(server: &Server, key_line: &str, expected: &str) -> Result<String> {
    let actual = fingerprint_of(key_line).with_context(|| format!("host key: {key_line}"))?;
    if actual != expected {
        bail!("host key changed while connecting: confirmed {expected}, got {actual}");
    }
    let fields: Vec<&str> = key_line.split_whitespace().collect();
    if fields.len() < 3 {
        bail!("unexpected host key: {key_line}");
    }
    Ok(if server.port == 22 {
        format!("{} {} {}", server.host, fields[1], fields[2])
    } else {
        format!(
            "[{}]:{} {} {}",
            server.host, server.port, fields[1], fields[2]
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints_a_key_line() {
        // Generated ed25519 key, only used to check the parsing path.
        let line = "example.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
        assert!(fingerprint_of(line).unwrap().starts_with("SHA256:"));
    }

    const KEY_LINE: &str = "example.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

    fn server(port: u16) -> Server {
        serde_json::from_str(&format!(
            r#"{{"id":"s","name":"n","host":"10.0.0.4","port":{port},"user":"root","auth":{{"kind":"key","path":null}},"probe":null}}"#
        ))
        .unwrap()
    }

    #[test]
    fn trust_refuses_a_key_that_no_longer_matches() {
        let confirmed = fingerprint_of(KEY_LINE).unwrap();
        assert!(entry_for(&server(22), KEY_LINE, &confirmed).is_ok());
        let error = entry_for(&server(22), KEY_LINE, "SHA256:not-the-one").unwrap_err();
        assert!(error.to_string().contains("host key changed"));
    }

    #[test]
    fn entry_for_uses_the_scan_line_type_not_the_first_one() {
        // A host answering with two types must pin the one the fingerprint names.
        let entry = entry_for(&server(2222), KEY_LINE, &fingerprint_of(KEY_LINE).unwrap()).unwrap();
        assert!(entry.starts_with("[10.0.0.4]:2222 ssh-ed25519 "));
    }

    #[test]
    fn target_formats_non_default_ports() {
        let mut server: Server = serde_json::from_str(
            r#"{"id":"s","name":"n","host":"10.0.0.4","port":2222,"user":"root","auth":{"kind":"key","path":null},"probe":null}"#,
        )
        .unwrap();
        assert_eq!(target(&server), "[10.0.0.4]:2222");
        server.port = 22;
        assert_eq!(target(&server), "10.0.0.4");
    }
}
