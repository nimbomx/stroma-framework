//! Text kept under a key for some seconds: in memory, in the database or in Redis.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::db::{self, Clock, Db, Migrations};
use crate::{Problem, sql};

/// The cache did not answer.
#[derive(Debug, Clone, thiserror::Error)]
#[error("la caché no responde: {0}")]
pub struct CacheError(pub String);

impl From<db::Error> for CacheError {
    fn from(e: db::Error) -> Self {
        Self(e.to_string())
    }
}
#[cfg(feature = "redis")]
impl From<redis::RedisError> for CacheError {
    fn from(e: redis::RedisError) -> Self {
        Self(e.to_string())
    }
}
impl From<CacheError> for Problem {
    fn from(e: CacheError) -> Self {
        Self::internal(e)
    }
}

/// The table of `Cache::sql`. PostgreSQL does not write it to its log, so it is faster, and a crash empties it.
pub fn migrations() -> Migrations {
    Migrations::new("stroma.cache").step_for(
        "cache",
        "CREATE TABLE stroma_cache (key TEXT PRIMARY KEY, value TEXT NOT NULL, until {int} NOT NULL); CREATE INDEX stroma_cache_until ON stroma_cache (until)",
        "CREATE UNLOGGED TABLE stroma_cache (key TEXT PRIMARY KEY, value TEXT NOT NULL, until {int} NOT NULL); CREATE INDEX stroma_cache_until ON stroma_cache (until)",
    )
}

type Kept = HashMap<String, (String, i64)>;

/// What `allow` counts in memory. When `new` fills up it becomes `old`, and what `old` had is dropped, but a key in use moves back to `new`.
/// So a flood of invented keys neither erases the count of who keeps trying, nor closes the door to who arrives.
#[derive(Default)]
struct Counts {
    new: HashMap<String, (i64, i64)>,
    old: HashMap<String, (i64, i64)>,
}

/// How many keys each half of `Counts` holds.
const HALF: usize = 50_000;

impl Counts {
    /// Counts one more and returns how many there are. The seconds count from the first time.
    fn add(&mut self, now: i64, key: &str, seconds: i64) -> i64 {
        if let Some((n, until)) = self.new.get_mut(key) {
            (*n, *until) = if *until > now { (n.saturating_add(1), *until) } else { (1, now + seconds) };
            return *n;
        }
        let (n, until) = self.old.remove(key).filter(|(_, until)| *until > now).map_or((1, now + seconds), |(n, until)| (n.saturating_add(1), until));
        if self.new.len() >= HALF {
            self.old = std::mem::take(&mut self.new);
        }
        self.new.insert(key.into(), (n, until));
        n
    }
}

/// The cache. Cloning it is cheap, and every clone sees the same.
#[derive(Clone)]
pub struct Cache(Home);

#[derive(Clone)]
enum Home {
    Memory(Arc<Memory>, Clock),
    Sql(Db),
    #[cfg(feature = "redis")]
    Redis(crate::redis::Redis),
}

#[derive(Default)]
struct Memory {
    kept: Mutex<Kept>,
    counts: Mutex<Counts>,
}

/// Room for ten thousand keys in memory. A full house drops what expired, and starts again if that was not enough.
const ROOM: usize = 10_000;

fn open(m: &Memory) -> MutexGuard<'_, Kept> {
    m.kept.lock().unwrap_or_else(PoisonError::into_inner)
}

fn keep(m: &mut Kept, now: i64, key: &str, value: String, seconds: i64) {
    if m.len() >= ROOM {
        m.retain(|_, (_, until)| *until > now);
        if m.len() >= ROOM {
            m.clear();
        }
    }
    m.insert(key.into(), (value, now + seconds));
}

impl Cache {
    /// In this process. Another one does not see it.
    pub fn memory() -> Self {
        Self::memory_with(Clock::default())
    }
    /// In this process, with another clock.
    pub fn memory_with(clock: Clock) -> Self {
        Self(Home::Memory(Arc::default(), clock))
    }
    /// In the database, shared by every process. It needs `cache::migrations()`.
    pub fn sql(db: &Db) -> Self {
        Self(Home::Sql(db.clone()))
    }
    /// In Redis.
    #[cfg(feature = "redis")]
    pub fn redis(redis: &crate::redis::Redis) -> Self {
        Self(Home::Redis(redis.clone()))
    }

    /// What is kept under `key`.
    pub async fn get(&self, key: &str) -> Result<Option<String>, CacheError> {
        Ok(match &self.0 {
            Home::Memory(m, c) => open(m).get(key).filter(|(_, until)| *until > c.now()).map(|(v, _)| v.clone()),
            Home::Sql(db) => {
                let t = db.now();
                sql!("SELECT value FROM stroma_cache WHERE key = {key} AND until > {t}").scalar_opt(db).await?
            }
            #[cfg(feature = "redis")]
            Home::Redis(r) => redis::cmd("GET").arg(r.key(&format!("cache:{key}"))).query_async(&mut r.connection()).await?,
        })
    }

    /// Keeps `value` for some seconds.
    pub async fn put(&self, key: &str, value: &str, seconds: i64) -> Result<(), CacheError> {
        match &self.0 {
            Home::Memory(m, c) => keep(&mut open(m), c.now(), key, value.into(), seconds),
            Home::Sql(db) => {
                let t = db.now();
                sql!("INSERT INTO stroma_cache (key, value, until) VALUES ({key}, {value}, {t + seconds}) ON CONFLICT (key) DO UPDATE SET value = excluded.value, until = excluded.until")
                    .exec(db)
                    .await?;
                // One write in about sixty sweeps what expired...
                if t % 60 == 0 {
                    sql!("DELETE FROM stroma_cache WHERE until <= {t}").exec(db).await?;
                }
            }
            #[cfg(feature = "redis")]
            Home::Redis(r) => {
                redis::cmd("SET").arg(r.key(&format!("cache:{key}"))).arg(value).arg("EX").arg(seconds.max(1)).query_async(&mut r.connection()).await?
            }
        }
        Ok(())
    }

    /// Keeps `value` only if the key is free, and says whether it was. It also works as a lock.
    pub async fn add(&self, key: &str, value: &str, seconds: i64) -> Result<bool, CacheError> {
        Ok(match &self.0 {
            Home::Memory(m, c) => {
                let (mut m, now) = (open(m), c.now());
                let free = m.get(key).is_none_or(|(_, until)| *until <= now);
                if free {
                    keep(&mut m, now, key, value.into(), seconds);
                }
                free
            }
            Home::Sql(db) => {
                let t = db.now();
                sql!("INSERT INTO stroma_cache (key, value, until) VALUES ({key}, {value}, {t + seconds}) ON CONFLICT (key) DO UPDATE SET value = excluded.value, until = excluded.until WHERE stroma_cache.until <= {t}")
                    .exec(db)
                    .await?
                    > 0
            }
            #[cfg(feature = "redis")]
            Home::Redis(r) => {
                let done: Option<String> = redis::cmd("SET")
                    .arg(r.key(&format!("cache:{key}")))
                    .arg(value)
                    .arg("EX")
                    .arg(seconds.max(1))
                    .arg("NX")
                    .query_async(&mut r.connection())
                    .await?;
                done.is_some()
            }
        })
    }

    /// Adds `by` to a counter and returns it. The seconds count from the first time, and do not start again.
    pub async fn bump(&self, key: &str, by: i64, seconds: i64) -> Result<i64, CacheError> {
        Ok(match &self.0 {
            Home::Memory(m, c) => {
                let (mut m, now) = (open(m), c.now());
                match m.get_mut(key).filter(|(_, until)| *until > now) {
                    Some((v, _)) => {
                        let n = v.parse::<i64>().unwrap_or(0) + by;
                        *v = n.to_string();
                        n
                    }
                    None => {
                        keep(&mut m, now, key, by.to_string(), seconds);
                        by
                    }
                }
            }
            Home::Sql(db) => {
                let t = db.now();
                let v: String = sql!(
                    "INSERT INTO stroma_cache (key, value, until) VALUES ({key}, {by.to_string()}, {t + seconds}) ON CONFLICT (key) DO UPDATE SET
                     value = CASE WHEN stroma_cache.until <= {t} THEN excluded.value ELSE CAST(CAST(stroma_cache.value AS BIGINT) + CAST(excluded.value AS BIGINT) AS TEXT) END,
                     until = CASE WHEN stroma_cache.until <= {t} THEN excluded.until ELSE stroma_cache.until END RETURNING value"
                )
                .scalar(db)
                .await?;
                v.parse().unwrap_or(0)
            }
            #[cfg(feature = "redis")]
            Home::Redis(r) => redis::Script::new(
                "local n = redis.call('INCRBY', KEYS[1], ARGV[1]) if redis.call('TTL', KEYS[1]) < 0 then redis.call('EXPIRE', KEYS[1], ARGV[2]) end return n",
            )
            .key(r.key(&format!("cache:{key}")))
            .arg(by)
            .arg(seconds.max(1))
            .invoke_async(&mut r.connection())
            .await?,
        })
    }

    /// Drops a key.
    pub async fn forget(&self, key: &str) -> Result<(), CacheError> {
        match &self.0 {
            Home::Memory(m, _) => drop(open(m).remove(key)),
            Home::Sql(db) => drop(sql!("DELETE FROM stroma_cache WHERE key = {key}").exec(db).await?),
            #[cfg(feature = "redis")]
            Home::Redis(r) => redis::cmd("DEL").arg(r.key(&format!("cache:{key}"))).query_async(&mut r.connection()).await?,
        }
        Ok(())
    }

    /// The kept value of `key`, or the one that `make` computes, which stays for some seconds.
    /// When the cache does not answer it computes the value, since a cache must not stop the page.
    pub async fn remember<T, E, Fut>(&self, key: &str, seconds: i64, make: impl FnOnce() -> Fut) -> Result<T, E>
    where
        T: Serialize + DeserializeOwned,
        Fut: Future<Output = Result<T, E>>,
    {
        match self.get(key).await {
            Ok(Some(s)) => {
                if let Ok(x) = serde_json::from_str(&s) {
                    return Ok(x);
                }
            }
            Ok(None) => {}
            Err(e) => tracing::warn!("{e}"),
        }
        let fresh = make().await?;
        if let Ok(s) = serde_json::to_string(&fresh)
            && let Err(e) = self.put(key, &s, seconds).await
        {
            tracing::warn!("{e}");
        }
        Ok(fresh)
    }

    /// Whether `key` may go on: at most `max` times in some seconds. For sign-up, searches or any costly route.
    pub async fn allow(&self, key: &str, max: i64, seconds: i64) -> Result<bool, CacheError> {
        if let Home::Memory(m, c) = &self.0 {
            return Ok(m.counts.lock().unwrap_or_else(PoisonError::into_inner).add(c.now(), key, seconds) <= max);
        }
        Ok(self.bump(&format!("limit:{key}"), 1, seconds).await? <= max)
    }

    /// Like `allow`, with the 429 already written.
    pub async fn limit(&self, key: &str, max: i64, seconds: i64) -> Result<(), Problem> {
        if self.allow(key, max, seconds).await? {
            return Ok(());
        }
        Err(Problem::too_many(seconds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flood_of_keys_does_not_erase_who_keeps_trying() {
        let mut c = Counts::default();
        assert_eq!((c.add(100, "a", 60), c.add(100, "a", 60)), (1, 2));
        for i in 0..3 * HALF {
            assert_eq!(c.add(101, &i.to_string(), 60), 1);
            if i % (HALF / 2) == 0 {
                c.add(101, "a", 60);
            }
        }
        assert!(c.new.len() <= HALF && c.old.len() <= HALF);
        assert_eq!(c.add(159, "a", 60), 9);
        assert_eq!(c.add(160, "a", 60), 1);
    }
}
