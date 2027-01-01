//! PostgreSQL or SQLite with the same code: queries, transactions and migrations.

mod advice;
mod column;
mod files;
mod join;
mod json;
mod lab;
pub(crate) mod migrate;
mod pg;
mod plan;
mod pool;
mod query;
mod review;
mod risk;
pub(crate) mod watch;

use std::future::Future;
use std::str::FromStr;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Sqlite, Transaction};
use tokio::sync::Mutex;

use pool::{Held, Pg};

pub use advice::{Advice, advice};
pub use column::{At, Cell, Column, Columns, Record};
pub use join::{JoinError, genesis, group, to_files, ungroup};
pub use json::Json;
pub use migrate::{MigrationError, Migrations, Piece, Place, Step, Stretch, migrate, places, status};
pub use pg::{Listener, Postgres};
pub use plan::{Change, EXPLAIN, Plan, Where, plan};
pub use query::{Kind, Query, ToValue, Value};
pub use review::review;
pub use risk::{Harm, Risk};
pub use watch::{Seen, watch};

/// Why a query did not happen.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A row with that value is already there. Holds the name of the constraint, or of the columns in SQLite.
    #[error("ya existe: {0}")]
    Unique(String),
    /// The query names a row that does not exist, or removes one that others use.
    #[error("rompe una referencia: {0}")]
    Reference(String),
    /// It overlaps another row that an exclusion constraint protects, such as two appointments at the same hour. Holds its name.
    #[error("se encima con otra fila: {0}")]
    Overlap(String),
    /// A value breaks a `CHECK`. Holds its name.
    #[error("no cumple una regla: {0}")]
    Check(String),
    /// One row was expected and there was none.
    #[error("no hay ninguna fila")]
    NotFound,
    /// The database did not answer, or refused the query. It is already in the log.
    #[error("la base falló: {0}")]
    Failed(String),
}

impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        match e {
            sqlx::Error::RowNotFound => Self::NotFound,
            sqlx::Error::Database(d) if d.is_unique_violation() => Self::Unique(d.constraint().map(Into::into).unwrap_or_else(|| d.message().into())),
            sqlx::Error::Database(d) if d.is_foreign_key_violation() => Self::Reference(d.constraint().unwrap_or("").into()),
            // SQLite says the name only inside of its message...
            sqlx::Error::Database(d) if d.is_check_violation() => Self::Check(d.message().rsplit(": ").next().unwrap_or("").into()),
            sqlx::Error::Database(d) => Self::Failed(format!("{} {}", d.code().unwrap_or_default(), d.message())),
            e => Self::Failed(e.to_string()),
        }
    }
}

impl From<Error> for crate::Problem {
    fn from(e: Error) -> Self {
        match e {
            Error::NotFound => Self::new(404, "Eso no existe."),
            Error::Unique(_) => Self::new(409, "Eso ya existe."),
            Error::Reference(_) => Self::new(409, "Otra cosa lo usa, o lo que pide no existe."),
            Error::Overlap(_) => Self::new(409, "Eso ya está ocupado."),
            Error::Check(_) => Self::new(422, "Un dato no cumple las reglas."),
            Error::Failed(_) => Self::new(503, "Algo falló. Intenta de nuevo."),
        }
    }
}

/// Which SQL the database speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// PostgreSQL.
    Postgres,
    /// SQLite.
    Sqlite,
}

/// The time of the application, in UTC seconds. A test can hold it still.
#[derive(Debug, Clone, Default)]
pub struct Clock(Option<Arc<AtomicI64>>);

impl Clock {
    /// A clock that only moves with `advance`.
    pub fn fixed(at: i64) -> Self {
        Self(Some(Arc::new(AtomicI64::new(at))))
    }
    /// Seconds since 1970.
    pub fn now(&self) -> i64 {
        match &self.0 {
            Some(t) => t.load(Ordering::Relaxed),
            None => SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64),
        }
    }
    /// Moves a fixed clock, in a test. The real one does not move: asking for it stops the test and says so.
    #[track_caller]
    pub fn advance(&self, seconds: i64) {
        let Some(t) = &self.0 else { panic!("este reloj es el de verdad y no se adelanta: abre la base con `Db::with_clock(Clock::fixed(..))`") };
        t.fetch_add(seconds, Ordering::Relaxed);
    }
}

type Slot<T> = Arc<Mutex<Option<T>>>;

#[derive(Clone)]
enum Link {
    Pg(Pg),
    Lite(SqlitePool),
    PgTx(Slot<Held>, Arc<AtomicU32>),
    LiteTx(Slot<Transaction<'static, Sqlite>>, Arc<AtomicU32>),
}
impl Link {
    fn is_pg(&self) -> bool {
        matches!(self, Self::Pg(_) | Self::PgTx(..))
    }
}

/// The database. Cloning it is cheap, and every clone shares the connections.
///
/// The one that `tx` hands you speaks inside the transaction, so a service made with it belongs to the transaction too.
#[derive(Clone)]
pub struct Db {
    link: Link,
    clock: Clock,
    rang: Arc<std::sync::Mutex<Option<Instant>>>,
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Db({:?}{})", self.dialect(), if self.in_tx() { ", tx" } else { "" })
    }
}

/// How the connections are opened.
#[derive(Debug, Clone)]
pub struct Options {
    /// The most connections at the same time.
    pub size: u32,
    /// How long a query waits for a free connection.
    pub wait: Duration,
    /// A PostgreSQL schema, so that these tables live apart from the others of the same database.
    pub schema: String,
}

impl Default for Options {
    fn default() -> Self {
        Self { size: 16, wait: Duration::from_secs(5), schema: String::new() }
    }
}

impl Db {
    /// Opens `postgres://user:password@host/base`, `sqlite:path/file.sqlite` or `sqlite::memory:`.
    /// Anything else is the path of a SQLite file, which is created if it is missing.
    pub async fn open(url: &str) -> Result<Self, Error> {
        Self::open_with(url, Options::default()).await
    }

    /// The same with other limits.
    pub async fn open_with(url: &str, o: Options) -> Result<Self, Error> {
        let link = if url.starts_with("postgres://") || url.starts_with("postgresql://") {
            Link::Pg(Pg::open(url, &o).await?)
        } else {
            let path = url.strip_prefix("sqlite:").unwrap_or(url);
            let memory = path == ":memory:";
            let c = if memory {
                SqliteConnectOptions::from_str("sqlite::memory:")?
            } else {
                SqliteConnectOptions::new().filename(path).create_if_missing(true).journal_mode(SqliteJournalMode::Wal)
            };
            let c = c.foreign_keys(true).synchronous(SqliteSynchronous::Normal).busy_timeout(o.wait);
            // Each connection to `:memory:` would be another database, so there is only one, and it never closes...
            let pool = SqlitePoolOptions::new().max_connections(if memory { 1 } else { o.size.min(8) }).acquire_timeout(o.wait);
            let pool = if memory { pool.idle_timeout(None).max_lifetime(None) } else { pool };
            Link::Lite(pool.connect_with(c).await?)
        };
        Ok(Self::on(link))
    }

    fn on(link: Link) -> Self {
        Self { link, clock: Clock::default(), rang: Arc::default() }
    }

    /// An empty SQLite that lives while it is used. For tests.
    pub async fn memory() -> Self {
        Self::open("sqlite::memory:").await.expect("SQLite en memoria")
    }

    /// The same database with another clock.
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// The time now, in UTC seconds.
    pub fn now(&self) -> i64 {
        self.clock.now()
    }

    /// The clock of the application.
    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// Which SQL it speaks.
    pub fn dialect(&self) -> Dialect {
        if self.link.is_pg() { Dialect::Postgres } else { Dialect::Sqlite }
    }

    /// Whether this one speaks inside a transaction.
    pub fn in_tx(&self) -> bool {
        matches!(self.link, Link::PgTx(..) | Link::LiteTx(..))
    }

    /// Whether it is time to tell the workers of the queue again. PostgreSQL commits the transactions that carry a notice one by one, and
    /// after a notice the workers keep looking for longer than this.
    pub(crate) fn rings(&self) -> bool {
        let mut last = self.rang.lock().unwrap_or_else(PoisonError::into_inner);
        let due = last.is_none_or(|t| t.elapsed() >= Duration::from_millis(20));
        if due {
            *last = Some(Instant::now());
        }
        due
    }

    /// PostgreSQL itself, for what only it has, such as `LISTEN` or `COPY`. Nothing with SQLite, nor inside a transaction.
    pub fn postgres(&self) -> Option<Postgres> {
        match &self.link {
            Link::Pg(p) => Some(p.itself()),
            _ => None,
        }
    }

    /// Runs `f` in a transaction: it stays if `f` answers `Ok`, and nothing stays if it fails, panics or is cancelled.
    /// Use only the `Db` that `f` receives. Inside another transaction it is a savepoint.
    ///
    /// ```
    /// # async fn e(db: stroma::Db) -> Result<(), stroma::db::Error> {
    /// use stroma::sql;
    /// db.tx(|tx| async move {
    ///     sql!("UPDATE cuentas SET saldo = saldo - 10 WHERE id = 1").exec(&tx).await?;
    ///     sql!("UPDATE cuentas SET saldo = saldo + 10 WHERE id = 2").exec(&tx).await
    /// }).await?;
    /// # Ok(()) }
    /// ```
    pub async fn tx<T, E, F, Fut>(&self, f: F) -> Result<T, E>
    where
        E: From<Error>,
        F: FnOnce(Db) -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        let inner = |link| Db { link, clock: self.clock.clone(), rang: self.rang.clone() };
        match &self.link {
            Link::Pg(p) => {
                let mut held = p.take().await?;
                held.begin();
                let slot = Arc::new(Mutex::new(Some(held)));
                let out = f(inner(Link::PgTx(slot.clone(), Arc::default()))).await;
                if let Some(held) = slot.lock().await.take() {
                    match &out {
                        Ok(_) => {
                            let _seen = watch::timer("COMMIT");
                            held.commit().await.map_err(|e| query::report(e.into(), "COMMIT"))?;
                        }
                        Err(_) => held.undo().await.map_err(Error::from)?,
                    }
                }
                out
            }
            // SQLite has one writer, and taking its turn at the start is what lets the others wait...
            Link::Lite(p) => {
                let slot = Arc::new(Mutex::new(Some(p.begin_with("BEGIN IMMEDIATE").await.map_err(Error::from)?)));
                let out = f(inner(Link::LiteTx(slot.clone(), Arc::default()))).await;
                if let Some(tx) = slot.lock().await.take() {
                    match &out {
                        Ok(_) => tx.commit().await.map_err(|e| query::report(Error::from(e), "COMMIT"))?,
                        Err(_) => tx.rollback().await.map_err(Error::from)?,
                    }
                }
                out
            }
            Link::PgTx(_, n) | Link::LiteTx(_, n) => {
                let name = format!("s{}", n.fetch_add(1, Ordering::Relaxed));
                Query::raw(format!("SAVEPOINT {name}")).exec(self).await?;
                let out = f(self.clone()).await;
                if out.is_err() {
                    Query::raw(format!("ROLLBACK TO SAVEPOINT {name}")).exec(self).await?;
                }
                Query::raw(format!("RELEASE SAVEPOINT {name}")).exec(self).await?;
                out
            }
        }
    }

    /// Runs several statements of your own code, without values.
    pub async fn script(&self, sql: &'static str) -> Result<(), Error> {
        query::script(self, sql.into()).await
    }

    /// Why the database cannot be used now, or nothing. For `App::health`.
    pub async fn problem(&self) -> Option<String> {
        match Query::raw("SELECT 1".into()).exec(self).await {
            Ok(_) => None,
            Err(e) => Some(e.to_string()),
        }
    }

    /// Closes the connections once their work ends.
    pub async fn close(&self) {
        match &self.link {
            Link::Pg(p) => p.close().await,
            Link::Lite(p) => p.close().await,
            _ => {}
        }
    }
}
