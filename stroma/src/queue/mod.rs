//! Background and scheduled jobs, in the database of the application or in Redis.

#[cfg(feature = "redis")]
mod redis;
mod sql;
mod worker;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::db::{self, Db};

pub use sql::migrations;
pub use worker::{Worker, backoff};

/// The data of a job. `KIND` names it in the database, so it must not change while jobs of it wait.
///
/// ```
/// use stroma::queue::Task;
/// #[stroma::data]
/// struct Cobrar { pedido: i64 }
/// impl Task for Cobrar { const KIND: &'static str = "cobrar"; }
/// ```
pub trait Task: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// Its name.
    const KIND: &'static str;
}

/// A job as a worker receives it.
#[derive(Debug, Clone, PartialEq, Eq, crate::Row)]
pub struct Job {
    /// Its number.
    pub id: i64,
    /// The queue where it was.
    pub queue: String,
    /// What it is.
    pub kind: String,
    /// The task, as JSON.
    pub args: String,
    /// 1 the first time, and 1 again after `retry_failed`.
    pub attempt: i64,
    /// How many times it may be tried.
    pub max_attempts: i64,
    /// How many times it was taken, ever. Only the worker with the last turn may close it.
    pub turn: i64,
}

/// How one job is queued.
#[derive(Debug, Clone)]
pub struct Options {
    /// Which queue. `default` at first.
    pub queue: String,
    /// Seconds to wait before the first attempt.
    pub delay: i64,
    /// 5 at first.
    pub max_attempts: i64,
    /// The lowest number goes first. 100 at first.
    pub priority: i64,
    /// While a job with this key waits or runs, another one is not added.
    pub unique: String,
}

impl Default for Options {
    fn default() -> Self {
        Self { queue: "default".into(), delay: 0, max_attempts: 5, priority: 100, unique: String::new() }
    }
}

impl Options {
    fn key(&self, kind: &str) -> Option<String> {
        (!self.unique.is_empty()).then(|| format!("{kind}:{}", self.unique))
    }
}

/// A job did not finish.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum Failed {
    /// Try again later.
    #[error("{0}")]
    Retry(String),
    /// Try again after this many seconds.
    #[error("{1}")]
    RetryIn(i64, String),
    /// Never try again.
    #[error("{0}")]
    Discard(String),
}

impl Failed {
    /// Try again later, because of `why`.
    pub fn retry(why: impl std::fmt::Display) -> Self {
        Self::Retry(why.to_string())
    }
    /// Try again after `seconds`, for whoever knows when, such as a service that says `Retry-After`.
    pub fn retry_in(seconds: i64, why: impl std::fmt::Display) -> Self {
        Self::RetryIn(seconds.max(0), why.to_string())
    }
    /// Trying again would not help.
    pub fn discard(why: impl std::fmt::Display) -> Self {
        Self::Discard(why.to_string())
    }
}

impl From<db::Error> for Failed {
    fn from(e: db::Error) -> Self {
        Self::retry(e)
    }
}

/// The place where jobs wait did not answer.
#[derive(Debug, Clone, thiserror::Error)]
#[error("la cola no responde: {0}")]
pub struct QueueError(pub String);

impl From<db::Error> for QueueError {
    fn from(e: db::Error) -> Self {
        Self(e.to_string())
    }
}
impl From<QueueError> for crate::Problem {
    fn from(e: QueueError) -> Self {
        Self::internal(e)
    }
}
impl From<QueueError> for db::Error {
    fn from(e: QueueError) -> Self {
        Self::Failed(e.0)
    }
}

/// How many jobs there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    /// They wait for their moment or for a worker.
    pub waiting: i64,
    /// A worker has them.
    pub running: i64,
    /// Nobody will try them again.
    pub failed: i64,
}

/// Where jobs wait. Cloning it is cheap.
#[derive(Clone)]
pub struct Queue(Home);

#[derive(Clone)]
enum Home {
    Sql(Db),
    #[cfg(feature = "redis")]
    Redis(crate::redis::Redis, db::Clock),
}

macro_rules! home {
    ($me:expr, $m:ident ( $($a:expr),* )) => {
        match &$me.0 {
            Home::Sql(db) => sql::$m(db, $($a),*).await.map_err(QueueError::from),
            #[cfg(feature = "redis")]
            Home::Redis(r, c) => redis::$m(r, c, $($a),*).await,
        }
    };
}

impl Queue {
    /// Jobs in the database. Made with the `Db` of a transaction, a job exists only if the transaction stays.
    pub fn sql(db: &Db) -> Self {
        Self(Home::Sql(db.clone()))
    }

    /// Jobs in Redis. They do not belong to your transactions.
    #[cfg(feature = "redis")]
    pub fn redis(redis: &crate::redis::Redis) -> Self {
        Self(Home::Redis(redis.clone(), db::Clock::default()))
    }

    /// Adds a job. It says false when `unique` found the same one already there.
    pub async fn push<T: Task>(&self, task: &T, options: Options) -> Result<bool, QueueError> {
        let args = serde_json::to_string(task).map_err(|e| QueueError(e.to_string()))?;
        self.add(T::KIND, &args, &options).await
    }

    /// Adds a job by the name of its kind.
    pub async fn add(&self, kind: &str, args: &str, options: &Options) -> Result<bool, QueueError> {
        home!(self, add(kind, args, options))
    }

    /// Takes one due job of `queues` for `lease` seconds. If its worker dies, the job comes back after that.
    pub async fn take(&self, queues: &[String], lease: i64) -> Result<Option<Job>, QueueError> {
        home!(self, take(queues, lease))
    }

    /// Keeps the job for `lease` seconds more. It says false when it is no longer ours.
    pub async fn renew(&self, job: &Job, lease: i64) -> Result<bool, QueueError> {
        home!(self, renew(job, lease))
    }

    /// The job ended well. Nothing of it stays.
    pub async fn done(&self, job: &Job) -> Result<(), QueueError> {
        home!(self, done(job))
    }

    /// Runs it again in `wait` seconds, or keeps it as failed when there is no `wait`. It says false when another worker has it now.
    pub async fn put_back(&self, job: &Job, wait: Option<i64>, why: &str) -> Result<bool, QueueError> {
        home!(self, put_back(job, wait, why))
    }

    /// How many jobs wait, run and failed.
    pub async fn counts(&self) -> Result<Counts, QueueError> {
        home!(self, counts())
    }

    /// Sends the failed jobs back to wait, and says how many.
    pub async fn retry_failed(&self) -> Result<i64, QueueError> {
        home!(self, retry_failed())
    }

    fn database(&self) -> Option<&Db> {
        match &self.0 {
            Home::Sql(db) => Some(db),
            #[cfg(feature = "redis")]
            Home::Redis(..) => None,
        }
    }
}
