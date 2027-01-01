use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use jiff::{Timestamp, tz::TimeZone};
use tokio::sync::Notify;
use tokio::task::{JoinError, JoinHandle, JoinSet};

use super::{Failed, Job, Options, Queue, QueueError, Task, sql};
use crate::db::{Db, Postgres};
use crate::program::Stop;

type Run = Arc<dyn Fn(Job) -> Pin<Box<dyn Future<Output = Result<(), Failed>> + Send>> + Send + Sync>;

type GaveUp = Arc<dyn Fn(Job, String) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

struct Repeat {
    name: String,
    cron: croner::Cron,
    kind: &'static str,
    args: String,
    options: Options,
}

/// Takes jobs and runs them. Give it to `Program::task`, in the process of the web or in another.
///
/// ```no_run
/// # use stroma::queue::{Failed, Queue, Task, Worker};
/// # #[stroma::data] struct Cobrar { pedido: i64 }
/// # impl Task for Cobrar { const KIND: &'static str = "cobrar"; }
/// # fn e(db: stroma::Db, app: stroma::App) {
/// let worker = Worker::new(Queue::sql(&db)).on(|t: Cobrar| async move {
///     println!("cobro {}", t.pedido);
///     Ok(())
/// });
/// let program = stroma::Program::new().serve(app, "127.0.0.1:8080").task(|stop| worker.run(stop));
/// # }
/// ```
pub struct Worker {
    queue: Queue,
    handlers: HashMap<&'static str, Run>,
    queues: Vec<String>,
    lease: i64,
    size: usize,
    repeats: Vec<Repeat>,
    clock: Option<Db>,
    waits: Vec<i64>,
    gave_up: Option<GaveUp>,
}

/// Says which job was left half done, when its worker is let go before it ends.
struct Cut(i64, String, bool);

impl Drop for Cut {
    fn drop(&mut self) {
        if !self.2 {
            tracing::warn!("trabajo {} {}: se cortó a la mitad, y otro lo tomará cuando termine su plazo", self.0, self.1);
        }
    }
}

/// Seconds before attempt `n + 1`: 15 s, 30 s, 1 min, 2 min... up to an hour.
pub fn backoff(n: i64) -> i64 {
    15i64.saturating_mul(1 << (n - 1).clamp(0, 10)).min(3600)
}

// After a job or a notice, how many times a worker looks again soon, and how often...
const LOOKS: u32 = 3;
const SOON: Duration = Duration::from_millis(100);

impl Worker {
    /// Without handlers yet. It runs up to 8 jobs at the same time.
    pub fn new(queue: Queue) -> Self {
        Self { queue, handlers: HashMap::new(), queues: vec!["default".into()], lease: 60, size: 8, repeats: vec![], clock: None, waits: vec![], gave_up: None }
    }

    /// What to do with each job of one kind.
    pub fn on<T, F, Fut>(self, f: F) -> Self
    where
        T: Task,
        F: Fn(T) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), Failed>> + Send + 'static,
    {
        self.on_job(move |t, _| f(t))
    }

    /// Like `on`, with the job too, for who needs its number or its attempt.
    pub fn on_job<T, F, Fut>(mut self, f: F) -> Self
    where
        T: Task,
        F: Fn(T, Job) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), Failed>> + Send + 'static,
    {
        let f = Arc::new(f);
        let run: Run = Arc::new(move |job| {
            let f = f.clone();
            Box::pin(async move {
                // Data that cannot be read will not be better next time...
                let task = serde_json::from_str(&job.args).map_err(|e| Failed::Discard(format!("datos ilegibles: {e}")))?;
                f(task, job).await
            })
        });
        assert!(self.handlers.insert(T::KIND, run).is_none(), "dos manejadores para «{}»", T::KIND);
        self
    }

    /// Seconds to wait before the second attempt, the third and so on. The last one repeats. Without this, `backoff` says.
    /// `Failed::retry_in` wins over it.
    pub fn waits(mut self, seconds: &[i64]) -> Self {
        self.waits = seconds.to_vec();
        self
    }

    /// Runs when a job will not be tried again, with the reason: to tell a person, or to leave what it was about in order.
    /// Afterwards the job stays among the failed ones.
    ///
    /// If the process dies before `f` ends, another worker takes the job again and `f` hears of it then. So it may run twice.
    pub fn on_failed<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Job, String) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.gave_up = Some(Arc::new(move |j, why| Box::pin(f(j, why))));
        self
    }

    /// Says that the job will not be tried again, and leaves it among the failed ones.
    async fn give_up(&self, job: Job, why: String) -> Result<(), QueueError> {
        // First the notice, while the job is still ours: if this process dies, it comes back to another worker...
        if let Some(f) = &self.gave_up {
            if !self.queue.renew(&job, self.lease).await? {
                return Ok(());
            }
            // In its own task, so that a panic there is not the end of the worker...
            if let Err(e) = self.keep(&job, tokio::spawn(f(job.clone(), why.clone()))).await {
                tracing::error!("el aviso de un trabajo que se rindió falló: {e}");
            }
        }
        self.queue.put_back(&job, None, &why).await.map(drop)
    }

    /// Waits for `work`, and keeps the job ours meanwhile.
    async fn keep<T>(&self, job: &Job, mut work: JoinHandle<T>) -> Result<T, JoinError> {
        let mut beat = tokio::time::interval(Duration::from_secs((self.lease as u64 / 3).max(1)));
        beat.tick().await;
        loop {
            tokio::select! {
                r = &mut work => return r,
                _ = beat.tick() => match self.queue.renew(job, self.lease).await {
                    Ok(true) => {}
                    Ok(false) => tracing::warn!("trabajo {} {}: perdió su turno y otro lo tiene", job.id, job.kind),
                    Err(e) => tracing::warn!("trabajo {}: no se pudo renovar, {e}", job.id),
                },
            }
        }
    }

    /// Which queues it takes from.
    pub fn queues(mut self, names: &[&str]) -> Self {
        self.queues = names.iter().map(|s| s.to_string()).collect();
        self
    }

    /// How many jobs it runs at the same time.
    pub fn size(mut self, n: usize) -> Self {
        self.size = n.max(1);
        self
    }

    /// Seconds before the job of a dead worker is given to another. A live one renews it by itself. 60 at first.
    pub fn lease(mut self, seconds: i64) -> Self {
        self.lease = seconds.max(3);
        self
    }

    /// Adds `task` each time that `cron` says: minute, hour, day, month and weekday, in UTC. `"0 13 * * 1-5"` is from Monday to
    /// Friday at 13:00. Of all the processes that run this, only one adds each job. The moments missed become a single one.
    ///
    /// `db` keeps the next moment, also when the jobs are in Redis. A `cron` that cannot be read is a mistake of the program, so it stops.
    pub fn every<T: Task>(mut self, db: &Db, name: &str, cron: &str, task: &T, options: Options) -> Self {
        let read = cron.parse().unwrap_or_else(|e| panic!("el horario `{name}` no se entiende (`{cron}`): {e}"));
        let args = serde_json::to_string(task).unwrap_or_else(|e| panic!("la tarea de `{name}` no cabe en JSON: {e}"));
        self.repeats.push(Repeat { name: name.into(), cron: read, kind: T::KIND, args, options });
        self.clock = Some(db.clone());
        self
    }

    /// Adds the repeated jobs whose moment arrived, and says how many.
    pub async fn tick(&self) -> Result<usize, QueueError> {
        let Some(db) = &self.clock else { return Ok(0) };
        let mut added = 0;
        for r in &self.repeats {
            let now = Timestamp::from_second(db.now()).unwrap_or_default().to_zoned_datetime(TimeZone::UTC);
            let next = r.cron.find_next_occurrence(&now, false).map_err(|e| QueueError(format!("horario `{}`: {e}", r.name)))?.timestamp().as_second();
            if sql::claim(db, &r.name, next).await? {
                self.queue.add(r.kind, &r.args, &r.options).await?;
                added += 1;
            }
        }
        Ok(added)
    }

    /// Takes one job and runs it. It says false when there was none.
    async fn one(&self) -> Result<bool, QueueError> {
        let Some(job) = self.queue.take(&self.queues, self.lease).await? else { return Ok(false) };
        let mut cut = Cut(job.id, job.kind.clone(), false);
        let done = self.close(job).await;
        cut.2 = true;
        done.map(|()| true)
    }

    /// Runs one job and says how it ended.
    async fn close(&self, job: Job) -> Result<(), QueueError> {
        // Its worker died on the last attempt...
        if job.attempt > job.max_attempts {
            return self.give_up(job, "su proceso se detuvo a la mitad".into()).await;
        }
        let Some(run) = self.handlers.get(job.kind.as_str()) else {
            tracing::error!("trabajo {} {}: nadie lo atiende", job.id, job.kind);
            let why = format!("nadie atiende «{}»", job.kind);
            return self.give_up(job, why).await;
        };
        // In its own task, so that a panic is one more failure and not the end of the worker...
        let result = self
            .keep(&job, tokio::spawn(run(job.clone())))
            .await
            .unwrap_or_else(|e| Err(Failed::Retry(if e.is_panic() { "hubo un panic".into() } else { e.to_string() })));
        let (wait, why) = match result {
            Ok(()) => return self.queue.done(&job).await,
            Err(Failed::Discard(why)) => {
                tracing::error!("trabajo {} {}: descartado, {why}", job.id, job.kind);
                (None, why)
            }
            Err(Failed::Retry(why)) => {
                let nth = (job.attempt.max(1) as usize - 1).min(self.waits.len().saturating_sub(1));
                (Some(self.waits.get(nth).copied().unwrap_or_else(|| backoff(job.attempt))), why)
            }
            Err(Failed::RetryIn(seconds, why)) => (Some(seconds), why),
        };
        if wait.is_some() {
            tracing::warn!("trabajo {} {}: falló {} de {}, {why}", job.id, job.kind, job.attempt, job.max_attempts);
        }
        match wait.filter(|_| job.attempt < job.max_attempts) {
            Some(w) => self.queue.put_back(&job, Some(w), &why).await.map(drop),
            None => self.give_up(job, why).await,
        }
    }

    /// Runs everything that is due, and says how many jobs it ran. For tests.
    pub async fn drain(&self) -> Result<usize, QueueError> {
        let mut n = 0;
        while self.one().await? {
            n += 1;
        }
        Ok(n)
    }

    /// Works until `stop`. A job that already started finishes first.
    pub async fn run(self, stop: Stop) {
        let size = self.size;
        let me = Arc::new(self);
        let bell = Arc::new(Notify::new());
        let mut set = JoinSet::new();
        for _ in 0..size {
            set.spawn(me.clone().work(bell.clone(), stop.clone()));
        }
        if let Some(pg) = me.queue.database().and_then(Db::postgres) {
            set.spawn(listen(pg, bell, stop.clone()));
        }
        if !me.repeats.is_empty() {
            let (me, stop) = (me.clone(), stop.clone());
            set.spawn(async move {
                while stop.run_until_cancelled(tokio::time::sleep(Duration::from_secs(1))).await.is_some() {
                    if let Err(e) = me.tick().await {
                        tracing::error!("{e}");
                    }
                }
            });
        }
        while set.join_next().await.is_some() {}
    }

    async fn work(self: Arc<Self>, bell: Arc<Notify>, stop: Stop) {
        // Without notices, looking is the only way to find out...
        let idle = Duration::from_millis(if self.queue.database().is_some_and(|d| d.postgres().is_some()) { 1000 } else { 250 });
        // Jobs that arrive together share one notice, so the last ones may come just after it...
        let mut looks = 0;
        while !stop.is_cancelled() {
            let busy = match self.one().await {
                Ok(b) => b,
                Err(e) => {
                    tracing::error!("{e}");
                    false
                }
            };
            if busy {
                looks = LOOKS;
                continue;
            }
            let wait = if looks > 0 { SOON } else { idle };
            looks = looks.saturating_sub(1);
            tokio::select! {
                () = stop.cancelled() => {}
                () = tokio::time::sleep(wait) => {}
                () = bell.notified() => looks = LOOKS,
            }
        }
    }
}

/// Rings `bell` with each notice, on a connection of its own. If it breaks, the workers still look every second.
async fn listen(pg: Postgres, bell: Arc<Notify>, stop: Stop) {
    loop {
        let one = async {
            let mut l = pg.listen("stroma_jobs").await?;
            loop {
                l.recv().await?;
                bell.notify_waiters();
            }
            #[allow(unreachable_code)]
            Ok::<(), crate::db::Error>(())
        };
        match stop.run_until_cancelled(one).await {
            None => return,
            Some(r) => tracing::warn!("la cola dejó de escuchar avisos: {:?}", r.err()),
        }
        if stop.run_until_cancelled(tokio::time::sleep(Duration::from_secs(1))).await.is_none() {
            return;
        }
    }
}
