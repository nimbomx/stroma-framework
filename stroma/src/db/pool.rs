//! The connections to PostgreSQL.
//!
//! Most of them belong to one query or transaction at a time. A few, the lanes, carry many short reads at once: the reads of several
//! requests leave in one packet and their answers come back in another, which is most of what a short read costs.
//!
//! The answers of a lane come in order, so a slow read delays those behind it. For that reason a statement only travels by a lane once it
//! has shown that it is quick, and stops doing it when it is not. Nothing that writes or waits for a lock ever goes there.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use deadpool::managed::{self, Metrics, Object, PoolError, QueueMode, RecycleError, RecycleResult, TimeoutType};
use futures_util::future::{join, join_all, join3};
use tokio::time::{Instant, timeout};
use tokio_postgres::{Error as PgError, Statement};

use super::pg::{Conn, Done, Maker, Postgres, ready};
use super::query::Value;
use super::{Error, Options};

/// How long a connection is trusted without asking whether it is still alive.
const FRESH: Duration = Duration::from_secs(1);
/// A connection lives this long, so that the server gives back the memory that it gathered.
const LIFE: Duration = Duration::from_secs(30 * 60);
/// How long a connection that was left in the middle has to end what it was doing. It keeps its place in the pool meanwhile,
/// so whoever cancels many slow queries cannot open more connections than `Options::size`.
const ENDING: Duration = Duration::from_secs(60);

/// A read that takes longer than this, in microseconds, is not for a lane.
const QUICK: u64 = 20_000;
/// How many times in a row a statement has to be quick before it goes by a lane. Each failure multiplies it by eight.
const TRIES: u32 = 3;
/// How many reads travel in one lane. Those that do not fit wait for a connection of their own.
const CROWD: usize = 100;
/// How many statements the pool knows. A program that writes its SQL each time starts over.
const KNOWN: usize = 2000;

impl managed::Manager for Maker {
    type Type = Conn;
    type Error = PgError;

    async fn create(&self) -> Result<Conn, PgError> {
        Ok(Conn::new(self.client().await?))
    }

    async fn recycle(&self, c: &mut Conn, m: &Metrics) -> RecycleResult<PgError> {
        if c.client.is_closed() || c.born.elapsed() > LIFE {
            return Err(RecycleError::message("ya no sirve"));
        }
        if m.last_used() > FRESH {
            c.settle().await?;
        }
        Ok(())
    }
}

/// `Pool` asks for its own manager, and the lanes open connections too.
struct Shared(Arc<Maker>);
impl managed::Manager for Shared {
    type Type = Conn;
    type Error = PgError;
    async fn create(&self) -> Result<Conn, PgError> {
        self.0.create().await
    }
    async fn recycle(&self, c: &mut Conn, m: &Metrics) -> RecycleResult<PgError> {
        self.0.recycle(c, m).await
    }
}

/// What the pool has learned of a statement.
struct Habit {
    /// It only reads, without waiting for anybody.
    reads: bool,
    /// How many times in a row it was quick.
    quick: AtomicU32,
    /// How many it needs.
    needs: AtomicU32,
}

impl Habit {
    fn new(sql: &str) -> Self {
        let t = sql.trim_start().to_ascii_uppercase();
        // `FOR UPDATE` and its relatives, and the locks that a program takes by hand...
        let waits = ["FOR UPDATE", "FOR SHARE", "FOR NO KEY", "FOR KEY", "PG_ADVISORY", "PG_SLEEP"].iter().any(|w| t.contains(w));
        Self { reads: t.starts_with("SELECT") && !waits, quick: AtomicU32::new(0), needs: AtomicU32::new(TRIES) }
    }
    fn by_lane(&self) -> bool {
        self.reads && self.quick.load(Relaxed) >= self.needs.load(Relaxed)
    }
    fn note(&self, us: u64) {
        if us <= QUICK {
            // It never counts past what it needs, so it cannot overflow...
            if self.quick.load(Relaxed) < self.needs.load(Relaxed) {
                self.quick.fetch_add(1, Relaxed);
            }
        } else {
            if self.by_lane() {
                self.needs.store(self.needs.load(Relaxed).saturating_mul(8).min(1 << 20), Relaxed);
            }
            self.quick.store(0, Relaxed);
        }
    }
}

/// A connection that many reads share.
#[derive(Default)]
struct Lane {
    conn: Mutex<Option<Arc<Conn>>>,
    opening: tokio::sync::Mutex<()>,
    flying: AtomicUsize,
    /// When the last answer arrived, or when the first question left after a rest.
    moved: AtomicU64,
}

impl Lane {
    fn now(&self) -> Option<Arc<Conn>> {
        let c = self.conn.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
        (!c.client.is_closed() && c.born.elapsed() < LIFE).then_some(c)
    }
}

struct Inner {
    maker: Arc<Maker>,
    pool: managed::Pool<Shared>,
    lanes: Vec<Arc<Lane>>,
    habits: Mutex<HashMap<Box<str>, Arc<Habit>>>,
    start: Instant,
}

#[derive(Clone)]
pub(super) struct Pg(Arc<Inner>);

impl Pg {
    /// Opens the first connection, so a wrong address is known at the start.
    pub(super) async fn open(url: &str, o: &Options) -> Result<Self, Error> {
        Self::with(Arc::new(Maker::new(url, o)?), o).await
    }

    pub(super) async fn with(maker: Arc<Maker>, o: &Options) -> Result<Self, Error> {
        // One of each four. With fewer than four, a slow transaction would leave too little for the others...
        let lanes = o.size / 4;
        // `create` ends by itself a little before, and it knows the reason...
        let making = o.wait + Duration::from_millis(500);
        let pool = managed::Pool::builder(Shared(maker.clone()))
            .max_size((o.size - lanes).max(1) as usize)
            .queue_mode(QueueMode::Lifo)
            .runtime(deadpool::Runtime::Tokio1)
            .wait_timeout(Some(o.wait))
            .create_timeout(Some(making))
            .recycle_timeout(Some(o.wait))
            .build()
            .map_err(|e| Error::Failed(e.to_string()))?;
        let lanes = (0..lanes).map(|_| Arc::default()).collect();
        let pg = Self(Arc::new(Inner { maker, pool, lanes, habits: Mutex::default(), start: Instant::now() }));
        pg.take().await?.keep();
        Ok(pg)
    }

    pub(super) fn itself(&self) -> Postgres {
        Postgres(self.0.maker.clone())
    }

    /// A connection that is free, or a new one.
    pub(super) async fn take(&self) -> Result<Held, Error> {
        match self.0.pool.get().await {
            Ok(c) => Ok(Held { conn: Some(c), in_tx: false, waiting: false, failed: false, later: vec![] }),
            Err(e) => Err(Error::Failed(match e {
                PoolError::Timeout(TimeoutType::Wait) => "todas las conexiones están ocupadas".into(),
                PoolError::Timeout(_) => "no contesta a tiempo".into(),
                PoolError::Backend(e) => format!("no se pudo conectar: {}", super::pg::reason(&e)),
                e => e.to_string(),
            })),
        }
    }

    /// Runs one statement, by a lane if it is known to be quick.
    pub(super) async fn run(&self, sql: &str, values: &[Value]) -> Result<Done, Error> {
        let habit = self.habit(sql);
        if habit.by_lane()
            && let Some((lane, conn)) = self.lane().await
        {
            let mut flight = Flight::new(self.clone(), lane, conn.clone(), habit);
            let r = conn.run(sql, values, true).await;
            flight.land(r.is_ok());
            return Ok(r?);
        }
        let held = self.take().await?;
        let start = self.us();
        let r = held.run(sql, values, true).await;
        if r.is_ok() {
            habit.note(self.us() - start);
        }
        Ok(held.after(r)?)
    }

    fn habit(&self, sql: &str) -> Arc<Habit> {
        let mut all = self.0.habits.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(h) = all.get(sql) {
            return h.clone();
        }
        if all.len() >= KNOWN {
            all.clear();
        }
        let h = Arc::new(Habit::new(sql));
        all.insert(sql.into(), h.clone());
        h
    }

    /// The lane with the fewest reads, leaving out those that stopped moving.
    async fn lane(&self) -> Option<(Arc<Lane>, Arc<Conn>)> {
        let now = self.us();
        let moving = |l: &&Arc<Lane>| {
            let n = l.flying.load(Relaxed);
            n == 0 || (n < CROWD && now.saturating_sub(l.moved.load(Relaxed)) < QUICK)
        };
        let lane = self.0.lanes.iter().filter(moving).min_by_key(|l| l.flying.load(Relaxed))?;
        if let Some(c) = lane.now() {
            return Some((lane.clone(), c));
        }
        // Who comes while it opens uses the other connections...
        let _alone = lane.opening.try_lock().ok()?;
        if self.0.pool.is_closed() {
            return None;
        }
        let made = timeout(self.0.maker.wait, self.0.maker.client()).await.ok()?.ok()?;
        let c = Arc::new(Conn::new(made));
        *lane.conn.lock().unwrap_or_else(PoisonError::into_inner) = Some(c.clone());
        Some((lane.clone(), c))
    }

    fn us(&self) -> u64 {
        self.0.start.elapsed().as_micros() as u64
    }

    pub(super) async fn close(&self) {
        self.0.pool.close();
        for l in &self.0.lanes {
            let _alone = l.opening.lock().await;
            let c = l.conn.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(c) = c {
                let _ = timeout(ENDING, c.settle()).await;
            }
        }
    }
}

/// A read on its way by a lane.
struct Flight {
    pg: Pg,
    lane: Arc<Lane>,
    conn: Arc<Conn>,
    habit: Arc<Habit>,
    start: u64,
    landed: bool,
}

impl Flight {
    fn new(pg: Pg, lane: Arc<Lane>, conn: Arc<Conn>, habit: Arc<Habit>) -> Self {
        let start = pg.us();
        if lane.flying.fetch_add(1, Relaxed) == 0 {
            lane.moved.store(start, Relaxed);
        }
        Self { pg, lane, conn, habit, start, landed: false }
    }

    /// The answer came. Its time counts since the answer before it, so whoever waited behind a slow one is not to blame.
    fn land(&mut self, good: bool) {
        self.landed = true;
        let now = self.pg.us();
        let before = self.lane.moved.swap(now, Relaxed);
        self.lane.flying.fetch_sub(1, Relaxed);
        if good {
            self.habit.note(now.saturating_sub(before.max(self.start)));
        }
    }
}

impl Drop for Flight {
    /// Nobody waits for the answer, but the server still works on it and the lane is not free.
    fn drop(&mut self) {
        if self.landed {
            return;
        }
        let mut rest =
            Self { pg: self.pg.clone(), lane: self.lane.clone(), conn: self.conn.clone(), habit: self.habit.clone(), start: self.start, landed: true };
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => drop(rt.spawn(async move {
                let good = rest.conn.settle().await.is_ok();
                rest.land(good);
            })),
            Err(_) => rest.land(false),
        }
    }
}

/// A connection while somebody uses it. It goes back to the pool with `keep`; if nobody calls it, because the query was cancelled
/// or broke, the connection ends first what it was doing.
pub(super) struct Held {
    conn: Option<Object<Shared>>,
    in_tx: bool,
    /// `BEGIN` has not left yet. It goes with the first statement, and saves a trip.
    waiting: bool,
    /// A statement of the transaction failed.
    failed: bool,
    /// Statements whose answer nobody needs. They go with the next one, or with `COMMIT`, and save a trip each.
    later: Vec<(Statement, Vec<Value>)>,
}

/// A few at most: what waits here holds its values in memory, and the transaction waits for all of them at once.
const LATER: usize = 8;

impl Held {
    /// The work ended well, or with a refusal that leaves the connection ready.
    pub(super) fn keep(mut self) {
        self.conn = None;
    }

    /// Keeps the connection if `r` leaves it ready.
    pub(super) fn after<T>(self, r: Result<T, PgError>) -> Result<T, PgError> {
        if ready(&r) {
            self.keep();
        }
        r
    }

    /// From here on, everything is one transaction.
    pub(super) fn begin(&mut self) {
        self.waiting = true;
    }

    /// Runs `work`, which talks to this connection, inside the transaction.
    pub(super) async fn inside<T>(&mut self, work: impl AsyncFnOnce(&Conn) -> Result<T, PgError>) -> Result<T, PgError> {
        let (first, later) = (std::mem::take(&mut self.waiting), std::mem::take(&mut self.later));
        self.in_tx = true;
        let r = match (first, later.is_empty()) {
            (false, true) => work(self).await,
            // `join` starts them in this order, so that is how the server hears them...
            (true, true) => {
                let (b, r) = join(self.client.batch_execute("BEGIN"), work(self)).await;
                b.and(r)
            }
            _ => {
                let begin = async { if first { self.client.batch_execute("BEGIN").await } else { Ok(()) } };
                let (b, l, r) = join3(begin, self.all(&later), work(self)).await;
                b.and(l).and(r)
            }
        };
        self.failed |= r.is_err();
        r
    }

    /// Leaves a statement for the next trip. It is known already whether the server understands it, but not yet whether it accepts it:
    /// that failure comes out of the next statement, or of `commit`.
    pub(super) async fn later(&mut self, sql: &str, values: Vec<Value>) -> Result<(), PgError> {
        if self.later.len() >= LATER {
            return self.inside(async |c| c.run(sql, &values, false).await.map(drop)).await;
        }
        match self.statement(sql, &values).await {
            Ok(s) => {
                self.later.push((s, values));
                Ok(())
            }
            // The transaction has to know that something failed in it, also when it had not started...
            Err(_) if self.waiting => self.inside(async |c| c.run(sql, &values, false).await.map(drop)).await,
            Err(e) => {
                self.failed = true;
                Err(e)
            }
        }
    }

    /// Starts all of them in their order.
    async fn all(&self, later: &[(Statement, Vec<Value>)]) -> Result<(), PgError> {
        // Never more than `LATER`, and up to 30 `join_all` asks them in line...
        let r = join_all(later.iter().map(|(s, values)| self.send(s, values))).await.into_iter().try_for_each(|r| r.map(drop));
        if r.is_err() {
            // One may have been prepared before a migration, and the next time has to start over...
            self.forget();
        }
        r
    }

    /// `COMMIT`. After a statement that failed, PostgreSQL answers it with a silent rollback, so whoever ignored that failure would
    /// believe that everything was saved. Here it fails.
    pub(super) async fn commit(mut self) -> Result<(), PgError> {
        if !self.later.is_empty() && !self.failed {
            // If one of them fails, PostgreSQL undoes everything at `COMMIT`...
            let r = self.inside(async |c| c.client.batch_execute("COMMIT").await).await;
            return self.after(r);
        }
        if self.waiting {
            self.keep();
            return Ok(());
        }
        if self.failed {
            self.inside(async |c| c.client.batch_execute("SELECT 1").await).await?;
        }
        self.end("COMMIT").await
    }

    /// `ROLLBACK`.
    pub(super) async fn undo(self) -> Result<(), PgError> {
        if self.waiting {
            self.keep();
            return Ok(());
        }
        self.end("ROLLBACK").await
    }

    async fn end(self, how: &str) -> Result<(), PgError> {
        let r = self.client.batch_execute(how).await;
        if r.is_ok() {
            self.keep();
        }
        r
    }
}

impl Deref for Held {
    type Target = Conn;
    fn deref(&self) -> &Conn {
        self.conn.as_ref().expect("la conexión vive hasta `keep`")
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let Some(c) = self.conn.take() else { return };
        let in_tx = self.in_tx;
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            drop(Object::take(c));
            return;
        };
        rt.spawn(async move {
            let clean = async { if in_tx { c.client.batch_execute("ROLLBACK").await } else { c.settle().await } };
            if !matches!(timeout(ENDING, clean).await, Ok(Ok(()))) {
                // Closing it is what makes the server forget the transaction...
                drop(Object::take(c));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_quick_reads_go_by_a_lane() {
        let h = Habit::new("SELECT 1");
        for _ in 0..TRIES {
            assert!(!h.by_lane());
            h.note(100);
        }
        assert!(h.by_lane());
        // One slow time is enough to leave, and coming back takes more...
        h.note(QUICK + 1);
        for _ in 0..TRIES * 8 {
            assert!(!h.by_lane());
            h.note(100);
        }
        assert!(h.by_lane());
        for sql in ["UPDATE a SET b = 1", "WITH x AS (DELETE FROM a RETURNING b) SELECT * FROM x", " select b from a for update", "SELECT pg_advisory_lock(1)"]
        {
            let h = Habit::new(sql);
            (0..9).for_each(|_| h.note(1));
            assert!(!h.by_lane(), "{sql}");
        }
    }
}
