pub mod apps;
pub mod github;
pub mod hostkey;
pub mod license;
pub mod machine;
pub mod metrics;
pub mod probe;
pub mod services;
pub mod ssh;
pub mod store;

use anyhow::Result;

/// Drops terminal escape sequences (colours, cursor moves) so output that came
/// from an arbitrary container renders as plain text.
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            // CSI: ends at the first byte in @..~
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            // OSC: ends at BEL or ST
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            // Two-byte escapes such as ESC ( B.
            Some(_) => {}
            None => {}
        }
    }
    out
}

/// One connection, no writes: used to check a server before it is saved.
pub fn probe_only(server: &store::Server) -> Result<probe::Probe> {
    let out = ssh::run(server, probe::PROBE_SCRIPT)?;
    if !out.ok() {
        anyhow::bail!("ssh failed: {}", out.stderr.trim());
    }
    probe::parse(&out.stdout)
}

/// Probe a server over ssh and keep the result in the local database.
pub fn probe_server(store: &store::Store, server: &store::Server) -> Result<store::Server> {
    let probe = probe_only(server)?;
    store.set_probe(&server.id, &serde_json::to_value(&probe)?)?;
    let mut server = server.clone();
    server.probe = Some(serde_json::to_value(&probe)?);
    Ok(server)
}

#[cfg(test)]
mod tests {
    use super::strip_ansi;

    #[test]
    fn strips_colours_but_keeps_the_text() {
        assert_eq!(strip_ansi("\u{1b}[31mred\u{1b}[0m plain"), "red plain");
        assert_eq!(strip_ansi("\u{1b}]0;title\u{7}line"), "line");
        assert_eq!(strip_ansi("\u{1b}[2K\u{1b}[1Gnext"), "next");
        assert_eq!(strip_ansi("no escapes"), "no escapes");
    }
}
