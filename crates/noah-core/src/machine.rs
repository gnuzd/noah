//! Machine binding for licence tokens.
//!
//! The raw platform identifier never leaves this module: we derive a stable
//! pseudo-identifier with HMAC-SHA256 under a fixed public key and only ever
//! store, send or display that digest. Containers without a usable platform id
//! fall back to a random install id kept in the app data directory; the result
//! is marked `weak` so the UI can say the binding is weaker.

use anyhow::{Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hmac::{Hmac, Mac};
use serde::Serialize;
use sha2::Sha256;
use std::path::Path;

const KEY: &[u8] = b"noah-mid-v1";
const INSTALL_ID_FILE: &str = "install-id";
const INSTALL_ID_BYTES: usize = 32;

type HmacSha256 = Hmac<Sha256>;

/// The derived machine binding, plus whether it came from the fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MachineId {
    pub mid: String,
    pub weak: bool,
}

/// Derive `mid` from a raw platform identifier. Deterministic: the same raw
/// value always produces the same `mid`, and the raw value is not recoverable
/// from it.
pub fn derive(raw: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(KEY).expect("HMAC-SHA256 accepts keys of any length");
    mac.update(raw.trim().as_bytes());
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

/// A short form for the UI: the first 8 and last 4 characters, grouped.
pub fn short(mid: &str) -> String {
    if mid.len() < 12 {
        return mid.to_string();
    }
    let first = &mid[..8];
    let last = &mid[mid.len() - 4..];
    format!("{first}-{last}")
}

/// Read the platform machine identifier and derive its binding. Falls back to
/// a random install id stored in `app_data_dir`; the result is then `weak`.
pub fn current(app_data_dir: &Path) -> MachineId {
    if let Ok(raw) = machine_uid::get() {
        if !raw.trim().is_empty() {
            return MachineId {
                mid: derive(&raw),
                weak: false,
            };
        }
    }
    fallback(app_data_dir)
}

/// Use (or create once) the random install id in `app_data_dir`.
pub fn fallback(app_data_dir: &Path) -> MachineId {
    let raw = install_id(app_data_dir).unwrap_or_else(|_| random_id());
    MachineId {
        mid: derive(&raw),
        weak: true,
    }
}

fn install_id(dir: &Path) -> Result<String> {
    let path = dir.join(INSTALL_ID_FILE);
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let existing = existing.trim();
        if !existing.is_empty() {
            return Ok(existing.to_string());
        }
    }
    let id = random_id();
    std::fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    std::fs::write(&path, &id).with_context(|| format!("could not write {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(id)
}

fn random_id() -> String {
    let mut bytes = [0u8; INSTALL_ID_BYTES];
    getrandom::getrandom(&mut bytes).expect("the operating system has a CSPRNG");
    URL_SAFE_NO_PAD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "noah-machine-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn derivation_is_deterministic_and_not_the_raw_id() {
        let raw = "IOPlatformUUID-SECRET-VALUE";
        let a = derive(raw);
        let b = derive(raw);
        assert_eq!(a, b);
        assert_ne!(a, raw);
        assert!(!a.contains(raw));
        assert_eq!(a.len(), 43, "32 bytes base64url without padding");
        assert_ne!(a, derive("another-machine"));
    }

    #[test]
    fn short_form_groups_the_first_and_last_characters() {
        let mid = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefg";
        assert_eq!(short(mid), "ABCDEFGH-defg");
        // A short encoding is returned unchanged instead of panicking.
        assert_eq!(short("short"), "short");
    }

    #[test]
    fn fallback_install_id_is_stable_across_calls() {
        let dir = temp_dir("stable");
        let first = fallback(&dir);
        let second = fallback(&dir);
        assert_eq!(first, second);
        assert!(first.weak);
        assert_eq!(
            first.mid,
            derive(&std::fs::read_to_string(dir.join(INSTALL_ID_FILE)).unwrap())
        );
        let other = fallback(&temp_dir("other"));
        assert_ne!(first.mid, other.mid);
    }
}
