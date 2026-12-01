//! Blueprint for `crates/odmo-persistence/tests/support/mod.rs` (DB-Cycle 1).
//!
//! Spawns a completely isolated, ephemeral PostgreSQL 16 cluster in a unique temp
//! directory bound to a free loopback TCP port by launching `postgres` directly
//! (avoiding Windows `pg_ctl start` -> `cmd.exe` handle-inheritance hangs) and
//! tearing it down deterministically via `Drop` (`pg_ctl -m fast stop` + child
//! reap + directory removal) even on test panics.
//!
//! Parallel test execution (`cargo test -- --test-threads=4+` and `cargo nextest`):
//! - Uses a `Mutex<Weak<EphemeralPostgres>>` shared handle (NEVER a strong `static`,
//!   which would skip `Drop` on process exit) so concurrent tests in one binary share
//!   a single `postgres` process while each test gets its own isolated database cloned
//!   from `odmo_template` in ~8 ms (`CREATE DATABASE ... TEMPLATE odmo_template`).
//! - When the final `TestDb` drops, the `Arc` strong count reaches `0` and
//!   `EphemeralPostgres::drop()` stops PostgreSQL and deletes all scratch files.
//! - Retries port binding up to 3 times to stay race-free under multi-process `nextest`.

use std::fs::File;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use odmo_persistence::pg::{PgPortalStore, PgRepository};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

static CLUSTER_SEQ: AtomicU64 = AtomicU64::new(0);
static DB_SEQ: AtomicU64 = AtomicU64::new(0);
static SHARED_CLUSTER: Mutex<Weak<EphemeralPostgres>> = Mutex::new(Weak::new());

const TEMPLATE_DB: &str = "odmo_template";

pub struct EphemeralPostgres {
    pg_bin_dir: PathBuf,
    data_dir: PathBuf,
    log_file: PathBuf,
    port: u16,
    admin_url: String,
    child: Option<Child>,
    /// Serializes `CREATE DATABASE ... TEMPLATE odmo_template` (~8 ms each) so
    /// concurrent test threads never hit SQLSTATE 55006 ("being accessed by other users").
    template_lock: Mutex<()>,
}

/// Isolated per-test database handle backed by an ephemeral PostgreSQL 16 cluster.
/// Holding `_cluster: Arc<EphemeralPostgres>` guarantees the cluster stays alive for
/// the test and tears down cleanly when the last `TestDb` in the process drops.
pub struct TestDb {
    _cluster: Arc<EphemeralPostgres>,
    db_name: String,
    database_url: String,
    pool: PgPool,
}

impl TestDb {
    /// Returns a fresh, isolated database with all baseline migrations already applied
    /// (cloned from `odmo_template` in ~8 ms).
    pub async fn migrated() -> anyhow::Result<Self> {
        let cluster = EphemeralPostgres::shared_with_template().await?;
        cluster.create_test_db(true).await
    }

    /// Returns a fresh, empty database with NO migrations applied (for migration
    /// idempotency and DDL verification tests).
    pub async fn blank() -> anyhow::Result<Self> {
        let cluster = EphemeralPostgres::shared_with_template().await?;
        cluster.create_test_db(false).await
    }

    pub fn db_name(&self) -> &str {
        &self.db_name
    }

    pub fn database_url(&self) -> &str {
        &self.database_url
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub fn repository(&self) -> PgRepository {
        PgRepository::new(self.pool.clone())
    }

    pub fn portal_store(&self) -> PgPortalStore {
        PgPortalStore::new(self.pool.clone())
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        // Pool closes asynchronously on drop; when the final TestDb drops, `_cluster`
        // drops immediately after and `pg_ctl -m fast stop` terminates cleanly.
    }
}

impl EphemeralPostgres {
    pub fn start() -> anyhow::Result<Self> {
        let pg_bin_dir = resolve_pg_bin_dir()?;
        let mut last_err = None;

        // Retry up to 3 times in case another `nextest` process grabbed the loopback port
        // between `TcpListener::drop()` and `postgres` binding it.
        for _attempt in 0..3 {
            let port = pick_ephemeral_port()?;
            let root_dir = unique_scratch_dir();
            let data_dir = root_dir.join("pgdata");
            let log_file = root_dir.join("postgres.log");

            std::fs::create_dir_all(&root_dir).with_context(|| {
                format!("failed to create scratch directory {}", root_dir.display())
            })?;

            let mut instance = Self {
                pg_bin_dir: pg_bin_dir.clone(),
                data_dir,
                log_file,
                port,
                admin_url: format!("postgres://postgres@127.0.0.1:{port}/postgres"),
                child: None,
                template_lock: Mutex::new(()),
            };

            match (|| -> anyhow::Result<()> {
                instance.init_cluster()?;
                instance.start_cluster()?;
                instance.wait_until_ready(Duration::from_secs(15))?;
                Ok(())
            })() {
                Ok(()) => return Ok(instance),
                Err(err) => {
                    last_err = Some(err);
                    // `instance` drops here, cleaning up its scratch directory before retry.
                }
            }
        }

        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("failed to start ephemeral PostgreSQL")))
    }

    async fn shared_with_template() -> anyhow::Result<Arc<Self>> {
        // Fast path: reuse live shared cluster if another test thread already booted it.
        {
            let guard = SHARED_CLUSTER
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(existing) = guard.upgrade() {
                return Ok(existing);
            }
        }

        // Slow path: boot one cluster on a blocking thread, migrate `odmo_template`,
        // then publish via `Weak` (re-checking under the lock so parallel startups coalesce).
        let fresh = tokio::task::spawn_blocking(Self::start)
            .await
            .context("ephemeral postgres startup task panicked")??;
        fresh.prepare_migrated_template().await?;
        let fresh_arc = Arc::new(fresh);

        let mut guard = SHARED_CLUSTER
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(existing) = guard.upgrade() {
            drop(fresh_arc);
            return Ok(existing);
        }
        *guard = Arc::downgrade(&fresh_arc);
        Ok(fresh_arc)
    }

    async fn prepare_migrated_template(&self) -> anyhow::Result<()> {
        let admin_pool = PgPoolOptions::new()
            .max_connections(1)
            .connect(&self.admin_url)
            .await
            .context("failed to connect to ephemeral postgres admin db")?;

        sqlx::query(&format!("CREATE DATABASE {TEMPLATE_DB}"))
            .execute(&admin_pool)
            .await
            .context("failed to create template database")?;

        let template_url = self.db_url(TEMPLATE_DB);
        let template_pool = PgPoolOptions::new()
            .max_connections(2)
            .connect(&template_url)
            .await
            .context("failed to connect to template database")?;

        PgRepository::new(template_pool.clone())
            .migrate()
            .await
            .context("failed to migrate template database")?;

        // Close every connection to `odmo_template` before marking it as a template DB.
        template_pool.close().await;

        sqlx::query(&format!(
            "ALTER DATABASE {TEMPLATE_DB} WITH IS_TEMPLATE = true ALLOW_CONNECTIONS = false"
        ))
        .execute(&admin_pool)
        .await
        .context("failed to seal template database")?;

        admin_pool.close().await;
        Ok(())
    }

    async fn create_test_db(self: &Arc<Self>, from_template: bool) -> anyhow::Result<TestDb> {
        let seq = DB_SEQ.fetch_add(1, Ordering::Relaxed);
        let db_name = format!("odmo_t_{}_{}", std::process::id(), seq);

        let create_sql = if from_template {
            format!("CREATE DATABASE {db_name} TEMPLATE {TEMPLATE_DB}")
        } else {
            format!("CREATE DATABASE {db_name}")
        };

        // Run CREATE DATABASE via a short-lived blocking psql/admin step serialized on
        // `template_lock` so two threads never clone `odmo_template` simultaneously.
        let this = Arc::clone(self);
        let sql_clone = create_sql.clone();
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let _guard = this
                .template_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let output = Command::new(this.bin("psql"))
                .args([
                    "-h",
                    "127.0.0.1",
                    "-p",
                    &this.port.to_string(),
                    "-U",
                    "postgres",
                    "-d",
                    "postgres",
                    "-v",
                    "ON_ERROR_STOP=1",
                    "-c",
                    &sql_clone,
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output()
                .context("failed to invoke psql for CREATE DATABASE")?;
            if !output.status.success() {
                bail!(
                    "CREATE DATABASE failed ({}): {}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            Ok(())
        })
        .await
        .context("CREATE DATABASE task panicked")??;

        let database_url = self.db_url(&db_name);
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .acquire_timeout(Duration::from_secs(10))
            .connect(&database_url)
            .await
            .with_context(|| format!("failed to connect to test database {db_name}"))?;

        Ok(TestDb {
            _cluster: Arc::clone(self),
            db_name,
            database_url,
            pool,
        })
    }

    pub fn database_url(&self) -> &str {
        &self.admin_url
    }

    pub fn db_url(&self, db_name: &str) -> String {
        format!("postgres://postgres@127.0.0.1:{}/{db_name}", self.port)
    }

    fn bin(&self, name: &str) -> PathBuf {
        #[cfg(windows)]
        let file = format!("{name}.exe");
        #[cfg(not(windows))]
        let file = name.to_string();
        self.pg_bin_dir.join(file)
    }

    fn init_cluster(&self) -> anyhow::Result<()> {
        let output = Command::new(self.bin("initdb"))
            .arg("-D")
            .arg(&self.data_dir)
            .args([
                "-U",
                "postgres",
                "-A",
                "trust",
                "--encoding=UTF8",
                "--no-locale",
                "--no-sync",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .context("failed to execute initdb")?;

        if !output.status.success() {
            bail!(
                "initdb failed ({}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
        }
        Ok(())
    }

    fn start_cluster(&mut self) -> anyhow::Result<()> {
        // Launch `postgres` directly with file-backed stdio (never piped, never via `pg_ctl start`)
        // so Windows tests never hang on inherited pipe handles or detached `cmd.exe` wrappers.
        let stdout_log = File::create(&self.log_file).with_context(|| {
            format!("failed to create postgres log {}", self.log_file.display())
        })?;
        let stderr_log = stdout_log
            .try_clone()
            .context("failed to clone postgres log handle")?;

        let mut cmd = Command::new(self.bin("postgres"));
        cmd.arg("-D")
            .arg(&self.data_dir)
            .arg("-p")
            .arg(self.port.to_string())
            .arg("-h")
            .arg("127.0.0.1")
            .args([
                "-c",
                "fsync=off",
                "-c",
                "synchronous_commit=off",
                "-c",
                "full_page_writes=off",
                "-c",
                "max_connections=128",
                "-c",
                "shared_buffers=64MB",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout_log))
            .stderr(Stdio::from(stderr_log));

        #[cfg(not(windows))]
        {
            cmd.arg("-k").arg(&self.data_dir);
        }

        let child = cmd.spawn().context("failed to spawn postgres server")?;
        self.child = Some(child);
        Ok(())
    }

    fn wait_until_ready(&mut self, timeout: Duration) -> anyhow::Result<()> {
        let deadline = Instant::now() + timeout;
        let port_str = self.port.to_string();
        while Instant::now() < deadline {
            if let Some(child) = self.child.as_mut() {
                if let Some(exit) = child.try_wait().context("failed to poll postgres process")? {
                    let log_tail = std::fs::read_to_string(&self.log_file).unwrap_or_default();
                    bail!("postgres exited early ({exit})\nlog:\n{log_tail}");
                }
            }
            let status = Command::new(self.bin("pg_isready"))
                .args(["-h", "127.0.0.1", "-p", &port_str, "-U", "postgres", "-q"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .context("failed to execute pg_isready")?;
            if status.success() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let log_tail = std::fs::read_to_string(&self.log_file).unwrap_or_default();
        bail!(
            "PostgreSQL did not become ready on port {} within {:?}\nlog:\n{}",
            self.port,
            timeout,
            log_tail
        );
    }
}

impl Drop for EphemeralPostgres {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = Command::new(self.bin("pg_ctl"))
                .arg("-D")
                .arg(&self.data_dir)
                .args(["-m", "fast", "-w", "stop"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();

            // Reap the direct child process (force-kill only if fast stop failed).
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                }
            }
        }
        if let Some(root_dir) = self.data_dir.parent() {
            for _ in 0..15 {
                if std::fs::remove_dir_all(root_dir).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn resolve_pg_bin_dir() -> anyhow::Result<PathBuf> {
    let mut candidates = Vec::new();
    for env_key in ["ODMO_PG_BIN_DIR", "ODMO_PG_BIN", "PG_BIN_DIR"] {
        if let Ok(val) = std::env::var(env_key) {
            if !val.trim().is_empty() {
                candidates.push(PathBuf::from(val));
            }
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        candidates.extend(std::env::split_paths(&path_var));
    }
    #[cfg(windows)]
    {
        for major in ["16", "17", "15"] {
            candidates.push(PathBuf::from(format!(
                r"C:\Program Files\PostgreSQL\{major}\bin"
            )));
        }
    }
    #[cfg(not(windows))]
    {
        for dir in [
            "/usr/lib/postgresql/16/bin",
            "/usr/lib/postgresql/17/bin",
            "/usr/local/bin",
            "/opt/homebrew/opt/postgresql@16/bin",
        ] {
            candidates.push(PathBuf::from(dir));
        }
    }

    for dir in candidates {
        if has_pg_binaries(&dir) {
            return Ok(dir);
        }
    }

    bail!(
        "PostgreSQL binaries (initdb, postgres, pg_ctl, pg_isready, psql) not found. \
         Install PostgreSQL 16 or set ODMO_PG_BIN_DIR."
    )
}

fn has_pg_binaries(dir: &Path) -> bool {
    #[cfg(windows)]
    let required = ["initdb.exe", "postgres.exe", "pg_ctl.exe", "pg_isready.exe", "psql.exe"];
    #[cfg(not(windows))]
    let required = ["initdb", "postgres", "pg_ctl", "pg_isready", "psql"];
    required.iter().all(|bin| dir.join(bin).is_file())
}

fn pick_ephemeral_port() -> anyhow::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .context("failed to reserve ephemeral loopback TCP port")?;
    Ok(listener.local_addr()?.port())
}

fn unique_scratch_dir() -> PathBuf {
    let seq = CLUSTER_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "odmo-pg-{}-{}-{}",
        std::process::id(),
        seq,
        nanos
    ))
}
