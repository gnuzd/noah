use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: Auth,
    /// Last probe result, as JSON; `None` until the server has been connected to.
    pub probe: Option<serde_json::Value>,
    /// Hostname the gateway routes to the GitHub webhook receiver.
    #[serde(default)]
    pub hook_host: Option<String>,
}

/// Key auth keeps only a path: the private key stays on disk where ssh reads it,
/// so no secret is stored here. Password auth was dropped for that reason.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Auth {
    Key { path: Option<String> },
}

impl Server {
    /// A host, user or key path is pasted into an ssh command line. Anything
    /// that could be read as an option (`-oProxyCommand=…`) is refused here,
    /// before it is saved or used.
    pub fn validate(&self) -> Result<()> {
        if !valid_host(&self.host) {
            bail!("`{}` is not a hostname or IP address", self.host);
        }
        if !valid_user(&self.user) {
            bail!(
                "`{}` is not a unix user name (lowercase letters, digits, `_`, `-`, at most 32)",
                self.user
            );
        }
        if let Auth::Key { path: Some(path) } = &self.auth {
            if path.starts_with('-') || path.contains(['\n', '\0']) {
                bail!("`{path}` is not a usable key path");
            }
        }
        Ok(())
    }

    /// Rows written by an older version may predate `validate`; the key path is
    /// made absolute so `ssh -i` does not depend on the app's working directory.
    fn normalized(mut self) -> Self {
        if let Auth::Key { path: Some(path) } = &self.auth {
            if let Ok(real) = std::fs::canonicalize(path) {
                self.auth = Auth::Key {
                    path: Some(real.to_string_lossy().into_owned()),
                };
            }
        }
        self
    }
}

fn valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || host.starts_with('-') {
        return false;
    }
    if host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

fn valid_user(user: &str) -> bool {
    let mut chars = user.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c == '_')
        && user.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

pub struct Store {
    db: Connection,
}

impl Store {
    pub fn open(path: &std::path::Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let db = Connection::open(path)?;
        db.execute_batch(
            "create table if not exists servers (
                id text primary key,
                name text not null,
                host text not null,
                port integer not null,
                user text not null,
                auth text not null,
                probe text,
                hook_host text
            );
            create table if not exists deployments (
                id text primary key,
                server text not null,
                service text not null,
                started integer not null,
                seconds integer not null,
                status text not null,
                image text not null
            );
            create table if not exists license (
                id integer primary key check (id = 1),
                key text not null
            );
            create table if not exists samples (
                server text not null,
                service text not null,
                at integer not null,
                cpu real not null,
                mem real not null,
                net_rx integer not null,
                net_tx integer not null
            );",
        )?;
        if path != std::path::Path::new(":memory:") {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
            }
        }
        // Password auth is gone: those rows keep a secret nothing can use.
        db.execute(
            "update servers set auth = ?1 where auth like '%\"password\"%'",
            [serde_json::to_string(&Auth::Key { path: None })?],
        )?;
        // Databases made before hook_host existed gain the column in place.
        let _ = db.execute("alter table servers add column hook_host text", []);
        Ok(Self { db })
    }

    /// The activated licence key, if there is one. Verified in `license`, not
    /// here: a row that no longer verifies is still returned so the UI can say
    /// why instead of silently showing Free.
    pub fn license(&self) -> Result<Option<String>> {
        let mut stmt = self.db.prepare("select key from license where id = 1")?;
        let mut rows = stmt.query([])?;
        Ok(match rows.next()? {
            Some(row) => Some(row.get(0)?),
            None => None,
        })
    }

    /// One row at most: `null` removes it.
    pub fn set_license(&self, key: Option<&str>) -> Result<()> {
        match key {
            Some(key) => self.db.execute(
                "insert into license (id, key) values (1, ?1)
                 on conflict(id) do update set key = excluded.key",
                [key],
            )?,
            None => self.db.execute("delete from license", [])?,
        };
        Ok(())
    }

    pub fn servers(&self) -> Result<Vec<Server>> {
        let mut stmt = self.db.prepare(
            "select id, name, host, port, user, auth, probe, hook_host from servers order by name",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Server {
                id: row.get(0)?,
                name: row.get(1)?,
                host: row.get(2)?,
                port: row.get::<_, i64>(3)? as u16,
                user: row.get(4)?,
                auth: serde_json::from_str(&row.get::<_, String>(5)?)
                    .unwrap_or(Auth::Key { path: None }),
                probe: row
                    .get::<_, Option<String>>(6)?
                    .and_then(|json| serde_json::from_str(&json).ok()),
                hook_host: row.get(7)?,
            })
        })?;
        // A row that cannot be used safely is left out rather than handed to ssh.
        Ok(rows
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter(|server| match server.validate() {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("skipping server {}: {error}", server.id);
                    false
                }
            })
            .collect())
    }

    pub fn add_server(&self, server: &Server) -> Result<()> {
        server.validate()?;
        let server = server.clone().normalized();
        self.db.execute(
            "insert into servers (id, name, host, port, user, auth, probe) values (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                server.id,
                server.name,
                server.host,
                server.port as i64,
                server.user,
                serde_json::to_string(&server.auth)?,
                server.probe.as_ref().map(|probe| probe.to_string()),
            ],
        )?;
        Ok(())
    }

    pub fn update_server(&self, server: &Server) -> Result<()> {
        server.validate()?;
        let server = server.clone().normalized();
        self.db.execute(
            "update servers set name = ?2, host = ?3, port = ?4, user = ?5, auth = ?6, probe = ?7 where id = ?1",
            params![
                server.id,
                server.name,
                server.host,
                server.port as i64,
                server.user,
                serde_json::to_string(&server.auth)?,
                server.probe.as_ref().map(|probe| probe.to_string()),
            ],
        )?;
        Ok(())
    }

    pub fn set_probe(&self, id: &str, probe: &serde_json::Value) -> Result<()> {
        self.db.execute(
            "update servers set probe = ?2 where id = ?1",
            params![id, probe.to_string()],
        )?;
        Ok(())
    }

    pub fn set_hook_host(&self, id: &str, host: Option<&str>) -> Result<()> {
        self.db.execute(
            "update servers set hook_host = ?2 where id = ?1",
            params![id, host],
        )?;
        Ok(())
    }

    /// Keeps the last few runs per service; nothing else knows a deploy happened.
    pub fn record_deployment(
        &self,
        server: &str,
        service: &str,
        run: &crate::services::Deployment,
    ) -> Result<()> {
        self.db.execute(
            "insert or replace into deployments (id, server, service, started, seconds, status, image)
             values (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                run.id,
                server,
                service,
                run.started as i64,
                run.seconds as i64,
                run.status,
                run.image
            ],
        )?;
        self.db.execute(
            "delete from deployments where server = ?1 and service = ?2 and id not in (
                select id from deployments where server = ?1 and service = ?2
                order by started desc limit 20
             )",
            rusqlite::params![server, service],
        )?;
        Ok(())
    }

    pub fn deployments(
        &self,
        server: &str,
        service: &str,
    ) -> Result<Vec<crate::services::Deployment>> {
        let mut stmt = self.db.prepare(
            "select id, started, seconds, status, image from deployments
             where server = ?1 and service = ?2 order by started desc, rowid desc limit 20",
        )?;
        let rows = stmt.query_map(rusqlite::params![server, service], |row| {
            Ok(crate::services::Deployment {
                id: row.get(0)?,
                started: row.get::<_, i64>(1)? as u64,
                seconds: row.get::<_, i64>(2)? as u64,
                status: row.get(3)?,
                image: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// One row per stack, written by the app's once-a-minute sampler.
    pub fn add_samples(
        &self,
        server: &str,
        at: u64,
        rows: &[(String, crate::services::Stats)],
    ) -> Result<()> {
        let mut stmt = self.db.prepare(
            "insert into samples (server, service, at, cpu, mem, net_rx, net_tx)
             values (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for (service, stats) in rows {
            stmt.execute(rusqlite::params![
                server,
                service,
                at as i64,
                stats.cpu,
                stats.mem,
                stats.net_rx as i64,
                stats.net_tx as i64
            ])?;
        }
        Ok(())
    }

    /// Oldest first, so the chart can draw them in reading order.
    pub fn samples(
        &self,
        server: &str,
        service: &str,
        since: u64,
    ) -> Result<Vec<crate::services::Sample>> {
        let mut stmt = self.db.prepare(
            "select at, cpu, mem, net_rx, net_tx from samples
             where server = ?1 and service = ?2 and at >= ?3 order by at",
        )?;
        let rows = stmt.query_map(rusqlite::params![server, service, since as i64], |row| {
            Ok(crate::services::Sample {
                at: row.get::<_, i64>(0)? as u64,
                cpu: row.get(1)?,
                mem: row.get(2)?,
                net_rx: row.get::<_, i64>(3)? as u64,
                net_tx: row.get::<_, i64>(4)? as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// A minute of history per stack adds up; only a day is kept.
    pub fn prune_samples(&self, before: u64) -> Result<()> {
        self.db.execute(
            "delete from samples where at < ?1",
            rusqlite::params![before as i64],
        )?;
        Ok(())
    }

    pub fn remove_server(&self, id: &str) -> Result<()> {
        self.db
            .execute("delete from servers where id = ?1", params![id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_server() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let server = Server {
            id: "srv-1".into(),
            name: "hetzner".into(),
            host: "116.203.44.18".into(),
            port: 22,
            user: "root".into(),
            auth: Auth::Key { path: None },
            probe: Some(serde_json::json!({"docker": "27.2.0"})),
            hook_host: None,
        };
        store.add_server(&server).unwrap();
        let found = store.servers().unwrap();
        // The probe is written on insert, so a fresh row is not offline.
        assert_eq!(found[0].probe.as_ref().unwrap()["docker"], "27.2.0");
        assert_eq!(found[0].host, "116.203.44.18");

        store
            .set_probe("srv-1", &serde_json::json!({"docker": "27.2.0"}))
            .unwrap();
        assert_eq!(
            store.servers().unwrap()[0].probe.as_ref().unwrap()["docker"],
            "27.2.0"
        );

        store.remove_server("srv-1").unwrap();
        assert!(store.servers().unwrap().is_empty());
    }

    /// A licence key lives in a row of its own, created by `open` on a database
    /// that predates it, so an installed 0.2.x database gains it on upgrade.
    #[test]
    fn keeps_one_licence_key_across_reopens() {
        let path =
            std::env::temp_dir().join(format!("noah-store-license-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.license().unwrap(), None);
        store.set_license(Some("NOAH1.a.b")).unwrap();
        drop(store);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.license().unwrap().as_deref(), Some("NOAH1.a.b"));
        // Activating again replaces rather than appending.
        store.set_license(Some("NOAH1.c.d")).unwrap();
        assert_eq!(store.license().unwrap().as_deref(), Some("NOAH1.c.d"));
        store.set_license(None).unwrap();
        assert_eq!(store.license().unwrap(), None);

        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn refuses_hosts_and_users_that_look_like_ssh_options() {
        let base = Server {
            id: "s".into(),
            name: "n".into(),
            host: "10.0.0.4".into(),
            port: 22,
            user: "root".into(),
            auth: Auth::Key { path: None },
            probe: None,
            hook_host: None,
        };
        for good in ["10.0.0.4", "example.com", "my-host.example.com", "::1"] {
            assert!(
                Server {
                    host: good.into(),
                    ..base.clone()
                }
                .validate()
                .is_ok(),
                "{good}"
            );
        }
        for bad in ["", "-oProxyCommand=id", "host name", "a..b", "-", "a;b"] {
            assert!(
                Server {
                    host: bad.into(),
                    ..base.clone()
                }
                .validate()
                .is_err(),
                "{bad}"
            );
        }
        for good in ["root", "ubuntu", "_svc", "deploy-1"] {
            assert!(
                Server {
                    user: good.into(),
                    ..base.clone()
                }
                .validate()
                .is_ok(),
                "{good}"
            );
        }
        for bad in [
            "Root",
            "-root",
            "root@host",
            "a b",
            "1root",
            &"x".repeat(33),
        ] {
            assert!(
                Server {
                    user: bad.into(),
                    ..base.clone()
                }
                .validate()
                .is_err(),
                "{bad}"
            );
        }
        let dash_key = Server {
            auth: Auth::Key {
                path: Some("-oProxyCommand=id".into()),
            },
            ..base.clone()
        };
        assert!(dash_key.validate().is_err());
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        assert!(store
            .add_server(&Server {
                host: "-oProxyCommand=id".into(),
                ..base
            })
            .is_err());
    }

    #[test]
    fn rewrites_legacy_password_rows_to_key_auth() {
        // A file, so the migration can run on the second open like on app start.
        let path = std::env::temp_dir().join(format!("noah-store-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let stored = {
            let store = Store::open(&path).unwrap();
            store
                .db
                .execute(
                    "insert into servers (id, name, host, port, user, auth, probe)
                     values ('old', 'old', '10.0.0.4', 22, 'root', ?1, null)",
                    [r#"{"kind":"password","secret":"hunter2"}"#],
                )
                .unwrap();
            store
        };
        drop(stored);

        let store = Store::open(&path).unwrap();
        let found = store.servers().unwrap();
        assert!(matches!(found[0].auth, Auth::Key { path: None }));
        // The old secret is wiped, not just ignored.
        let auth: String = store
            .db
            .query_row("select auth from servers where id = 'old'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(!auth.contains("hunter2"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn keeps_a_day_of_samples_per_stack() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let stats = crate::services::Stats {
            cpu: 12.5,
            mem: 3.0,
            net_rx: 1_500,
            net_tx: 3_000,
        };
        store
            .add_samples("srv-1", 100, &[("web".into(), stats)])
            .unwrap();
        store
            .add_samples("srv-1", 200, &[("web".into(), stats)])
            .unwrap();
        store
            .add_samples("srv-1", 200, &[("db".into(), stats)])
            .unwrap();

        // Oldest first, and another stack is a different series.
        let web = store.samples("srv-1", "web", 0).unwrap();
        assert_eq!(web.len(), 2);
        assert_eq!(web[0].at, 100);
        assert_eq!(web[1].cpu, 12.5);
        assert_eq!(web[1].net_tx, 3_000);
        assert_eq!(store.samples("srv-1", "db", 0).unwrap().len(), 1);
        assert_eq!(store.samples("srv-1", "web", 150).unwrap().len(), 1);

        store.prune_samples(150).unwrap();
        assert_eq!(store.samples("srv-1", "web", 0).unwrap().len(), 1);
        assert_eq!(store.samples("srv-1", "db", 0).unwrap()[0].at, 200);
    }

    #[test]
    fn keeps_the_last_twenty_deployments() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        for i in 0..25u64 {
            let run = crate::services::Deployment {
                id: format!("{i}-web"),
                started: i,
                seconds: 1,
                status: if i == 24 { "failed" } else { "success" }.into(),
                image: "nginx:1".into(),
            };
            store.record_deployment("srv-1", "web", &run).unwrap();
        }
        let runs = store.deployments("srv-1", "web").unwrap();
        assert_eq!(runs.len(), 20);
        // A failed run is kept like any other, newest first.
        assert_eq!(runs[0].id, "24-web");
        assert_eq!(runs[0].status, "failed");
        assert_eq!(runs[19].started, 5);
    }
}
