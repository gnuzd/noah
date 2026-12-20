use std::process::Command;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("probe") => probe(),
        Some("--version" | "-V" | "version") => println!("noah-engine {VERSION}"),
        other => {
            eprintln!("usage: noah-engine probe | --version");
            if other.is_some() {
                std::process::exit(2);
            }
        }
    }
}

/// Same script the desktop app runs over ssh, so a local probe and a remote
/// probe can never disagree.
fn probe() {
    let out = Command::new("sh")
        .arg("-c")
        .arg(noah_core::probe::PROBE_SCRIPT)
        .output()
        .expect("running probe");
    let stdout = String::from_utf8_lossy(&out.stdout);
    match noah_core::probe::parse(&stdout) {
        Ok(probe) => println!(
            "{}",
            serde_json::to_string_pretty(&probe).expect("serialising")
        ),
        Err(err) => {
            eprintln!("probe failed: {err}");
            std::process::exit(1);
        }
    }
}
