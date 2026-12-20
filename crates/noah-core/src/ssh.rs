use crate::store::{Auth, Server};
use anyhow::{Context, Result};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Exec {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Exec {
    pub fn ok(&self) -> bool {
        self.code == 0
    }
}

/// One command's budget. A hung ssh used to hang the app until it gave up on
/// its own, which never happens for a remote process that stopped responding.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
/// Builds and pulls are legitimately slow; they still need a ceiling.
pub const LONG_TIMEOUT: Duration = Duration::from_secs(900);
/// A chatty container must not grow the heap; the rest of the output is dropped.
const OUTPUT_CAP: usize = 4 << 20;

fn ssh_base(server: &Server) -> Result<Command> {
    // Every caller ends up here, so one check covers all of them.
    server.validate()?;
    let mut ssh = Command::new("ssh");
    ssh.args([
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=8",
        // Fail a dead connection instead of waiting for TCP to notice.
        "-o",
        "ServerAliveInterval=15",
        "-o",
        "ServerAliveCountMax=3",
        "-o",
        "StrictHostKeyChecking=yes",
    ]);
    // One connection serves the next minute of polling instead of a new
    // handshake per call. `%C` is a hash of user, host and port.
    if let Some(control) = control_path() {
        let path = format!("ControlPath={control}");
        ssh.args([
            "-o",
            "ControlMaster=auto",
            "-o",
            "ControlPersist=60",
            "-o",
            &path,
        ]);
    }
    if let Auth::Key { path: Some(path) } = &server.auth {
        ssh.arg("-i").arg(path);
    }
    Ok(ssh)
}

fn destination(server: &Server) -> String {
    format!("{}@{}", server.user, server.host)
}

fn ssh_command(server: &Server) -> Result<Command> {
    let mut ssh = ssh_base(server)?;
    // `--`: a host that starts with `-` is a destination, never an option.
    ssh.arg("--").arg(destination(server));
    Ok(ssh)
}

/// Closes the persistent ssh master so the next command opens a new login
/// session, picking up any groups added since it started.
pub fn close_control(server: &Server) {
    let Ok(mut ssh) = ssh_base(server) else {
        return;
    };
    ssh.arg("-O").arg("exit").arg("--").arg(destination(server));
    let _ = ssh.stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// A socket in the user's own ssh directory, which ssh already made private.
/// Without one (agent users often have no `~/.ssh`) every call is a fresh
/// connection, which is slower but still correct.
fn control_path() -> Option<String> {
    let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
    let dir = home.join(".ssh");
    dir.is_dir()
        .then(|| dir.join("noah-%C").to_string_lossy().into_owned())
}

/// Starts a command that never ends on its own (`docker compose logs -f`) and
/// hands back the ssh child so the caller can read stdout and kill it later.
pub fn spawn(server: &Server, script: &str) -> Result<std::process::Child> {
    let mut ssh = ssh_command(server)?;
    ssh.arg("sh -s 2>&1");
    let mut child = ssh
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("starting ssh")?;
    {
        child
            .stdin
            .take()
            .context("ssh stdin")?
            .write_all(script.as_bytes())?;
    }
    Ok(child)
}

/// Runs one command on the server over the system `ssh`, so the user's own keys
/// and agent keep working. There is no daemon, no port and no TLS surface.
///
/// The host key must already be pinned: the dialog shows the fingerprint and
/// `hostkey::trust` writes it before anything is saved.
///
/// Auth is a key path or the user's ssh agent; there is no password path.
pub fn run(server: &Server, command: &str) -> Result<Exec> {
    run_with_timeout(server, command, DEFAULT_TIMEOUT)
}

/// `run` for the calls that pull images or bring a stack up.
pub fn run_with_timeout(server: &Server, command: &str, budget: Duration) -> Result<Exec> {
    let mut ssh = ssh_command(server)?;
    ssh.arg("sh -s");
    let mut child = ssh
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("starting ssh")?;
    let stdin = child.stdin.take().context("ssh stdin")?;
    let stdout = child.stdout.take().context("ssh stdout")?;
    let stderr = child.stderr.take().context("ssh stderr")?;

    // Both pipes are drained on their own threads: a command that fills stderr
    // while we block on stdout (or the reverse) would deadlock otherwise.
    let reader = std::thread::spawn(move || capture(stdout));
    let errors = std::thread::spawn(move || capture(stderr));
    let writer = feed(stdin, command);
    let (done, timed_out, slot) = watch(child, budget);

    let stdout = reader.join().unwrap_or_default();
    let stderr = errors.join().unwrap_or_default();
    let status = {
        let _ = writer.join();
        reap(done, slot)
    };
    let code = if timed_out.load(Ordering::SeqCst) {
        -1
    } else {
        status
    };
    Ok(Exec {
        code,
        stdout,
        stderr: if code == -1 {
            format!("timed out after {}s and was killed", budget.as_secs())
        } else {
            stderr
        },
    })
}

/// Same transport as `run`, but each line is handed to `on_line` as it arrives
/// so a long job can report progress. stderr is merged into that stream, which
/// means the error text shows up in `stdout` as well.
pub fn run_stream(server: &Server, command: &str, on_line: impl FnMut(&str)) -> Result<Exec> {
    let mut ssh = ssh_command(server)?;
    ssh.arg("sh -s 2>&1");
    let mut child = ssh
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("starting ssh")?;
    let stdin = child.stdin.take().context("ssh stdin")?;
    let stdout = child.stdout.take().context("ssh stdout")?;

    let writer = feed(stdin, command);
    let (done, timed_out, slot) = watch(child, LONG_TIMEOUT);

    let mut on_line = on_line;
    let mut text = String::new();
    let mut truncated = false;
    for line in BufReader::new(stdout).lines() {
        let line = crate::strip_ansi(&line?);
        // Stop growing once the ceiling is reached, but keep reading so the
        // child never blocks on a full pipe.
        if text.len() >= OUTPUT_CAP {
            if !truncated {
                truncated = true;
                text.push_str("\n… output truncated\n");
            }
            continue;
        }
        on_line(&line);
        text.push_str(&line);
        text.push('\n');
    }
    let status = {
        let _ = writer.join();
        reap(done, slot)
    };
    let code = if timed_out.load(Ordering::SeqCst) {
        text.push_str(&format!(
            "\ntimed out after {}s and was killed\n",
            LONG_TIMEOUT.as_secs()
        ));
        -1
    } else {
        status
    };
    Ok(Exec {
        code,
        stdout: text,
        stderr: String::new(),
    })
}

/// Writes the script on its own thread: a large remote output can fill the
/// stdout pipe before the child reads all of stdin.
fn feed(mut stdin: ChildStdin, script: &str) -> std::thread::JoinHandle<()> {
    let script = script.to_string();
    std::thread::spawn(move || {
        // Dropping stdin closes it, which is how `sh -s` learns the script ended.
        let _ = stdin.write_all(script.as_bytes());
    })
}

fn capture(pipe: impl Read) -> String {
    let mut kept = Vec::new();
    let mut pipe = pipe;
    // One byte over the cap tells us whether there was more.
    let mut over = [0u8; 1];
    let _ = (&mut pipe).take(OUTPUT_CAP as u64).read_to_end(&mut kept);
    let mut text = String::from_utf8_lossy(&kept).into_owned();
    if pipe.read(&mut over).unwrap_or(0) > 0 {
        text.push_str("\n… output truncated\n");
    }
    text
}

/// Kills the child when the budget runs out. Nothing else can: a remote command
/// that stopped responding holds its pipe open forever. The child comes back in
/// a slot so the caller can still wait for it.
type Slot = Arc<Mutex<Option<Child>>>;

fn watch(child: Child, budget: Duration) -> (mpsc::Sender<()>, Arc<AtomicBool>, Slot) {
    let hit = Arc::new(AtomicBool::new(false));
    let (done, wait) = mpsc::channel::<()>();
    let slot: Slot = Arc::new(Mutex::new(Some(child)));
    let flag = hit.clone();
    let shared = slot.clone();
    std::thread::spawn(move || {
        if wait.recv_timeout(budget).is_ok() {
            return;
        }
        flag.store(true, Ordering::SeqCst);
        if let Ok(mut held) = shared.lock() {
            if let Some(child) = held.as_mut() {
                let _ = child.kill();
            }
        }
    });
    (done, hit, slot)
}

/// Reaps the child without ever holding the child out of the watchdog's reach:
/// an exited child is already gone, a hung one is killed by the watchdog.
fn reap(done: mpsc::Sender<()>, slot: Slot) -> i32 {
    loop {
        let polled = {
            let mut held = slot.lock().unwrap_or_else(|poison| poison.into_inner());
            match held.as_mut() {
                // try_wait reaps a finished child, so no zombie is left behind.
                Some(child) => child.try_wait(),
                None => Ok(None),
            }
        };
        match polled {
            Ok(Some(status)) => {
                let _ = done.send(());
                return status.code().unwrap_or(-1);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => {
                let _ = done.send(());
                return -1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(host: &str, user: &str) -> Server {
        Server {
            id: "s".into(),
            name: "n".into(),
            host: host.into(),
            port: 22,
            user: user.into(),
            auth: Auth::Key { path: None },
            probe: None,
            hook_host: None,
        }
    }

    #[test]
    fn destination_comes_after_a_double_dash() {
        let command = ssh_command(&server("10.0.0.4", "root")).unwrap();
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let destination = args.iter().position(|arg| arg == "root@10.0.0.4").unwrap();
        assert_eq!(args[destination - 1], "--");
    }

    #[test]
    fn refuses_option_shaped_hosts_and_users() {
        assert!(ssh_command(&server("-oProxyCommand=id", "root")).is_err());
        assert!(ssh_command(&server("10.0.0.4", "-oProxyCommand=id")).is_err());
        assert!(ssh_command(&server("10.0.0.4", "root")).is_ok());
    }

    #[test]
    fn watchdog_kills_what_the_budget_runs_out_on() {
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        let (done, hit, slot) = watch(child, Duration::from_millis(100));
        let code = reap(done, slot);
        assert!(hit.load(Ordering::SeqCst), "the budget was not reported");
        assert_ne!(code, 0, "a killed child has no exit code");
    }

    #[test]
    fn watchdog_leaves_a_quick_command_alone() {
        let child = Command::new("true").spawn().unwrap();
        let (done, hit, slot) = watch(child, Duration::from_secs(5));
        let code = reap(done, slot);
        assert!(!hit.load(Ordering::SeqCst));
        assert_eq!(code, 0);
    }

    #[test]
    fn capture_stops_at_the_cap_and_says_so() {
        let big = std::io::repeat(b'x').take(OUTPUT_CAP as u64 + 10);
        let text = capture(big);
        assert!(text.ends_with("… output truncated\n"));
        assert!(text.len() <= OUTPUT_CAP + 40);
    }
}
