use super::{Counts, Job, Options};
use crate::db::{Db, Dialect, Error, Migrations};
use crate::sql;

/// The tables of the queue. Add them to those of your application.
pub fn migrations() -> Migrations {
    Migrations::new("stroma.queue").step(
        "jobs",
        "CREATE TABLE stroma_jobs (
            id {id},
            queue TEXT NOT NULL,
            kind TEXT NOT NULL,
            args TEXT NOT NULL,
            state TEXT NOT NULL CHECK (state IN ('waiting', 'running', 'failed')),
            priority {int} NOT NULL,
            attempt {int} NOT NULL DEFAULT 0,
            max_attempts {int} NOT NULL,
            turn {int} NOT NULL DEFAULT 0,
            run_at {int} NOT NULL,
            unique_key TEXT,
            error TEXT NOT NULL DEFAULT '',
            created_at {int} NOT NULL
        );
        CREATE INDEX stroma_jobs_due ON stroma_jobs (queue, priority, run_at, id) WHERE state <> 'failed';
        CREATE UNIQUE INDEX stroma_jobs_unique ON stroma_jobs (unique_key) WHERE state <> 'failed';
        CREATE TABLE stroma_schedule (name TEXT PRIMARY KEY, next_at {int} NOT NULL)",
    )
}

// A running job keeps in `run_at` the moment when its lease ends, so one condition finds both the due and the abandoned.

pub async fn add(db: &Db, kind: &str, args: &str, o: &Options) -> Result<bool, Error> {
    let t = db.now();
    let at = t + o.delay;
    let row = sql!(
        "INSERT INTO stroma_jobs (queue, kind, args, state, priority, max_attempts, run_at, unique_key, created_at)
         VALUES ({o.queue}, {kind}, {args}, 'waiting', {o.priority}, {o.max_attempts}, {at}, {o.key(kind)}, {t}) ON CONFLICT DO NOTHING"
    );
    // With a key, somebody wants to know whether it was new...
    let blind = o.unique.is_empty();
    if at > t || db.dialect() == Dialect::Sqlite || !db.rings() {
        if blind {
            return row.later(db).await.map(|()| true);
        }
        return Ok(row.exec(db).await? > 0);
    }
    // PostgreSQL delivers the notice when the transaction commits, never before. Those that carry one commit in line,
    // so few do and only one at a time, and a worker keeps looking for a moment after each notice to find the others...
    let added = sql!("WITH added AS (").and(row).and(sql!(
        "RETURNING id) SELECT (CASE WHEN pg_try_advisory_xact_lock(hashtext(current_schema()), hashtext('stroma_jobs'))
         THEN pg_notify('stroma_jobs', '')::text END) IS NOT NULL FROM added"
    ));
    if blind {
        return added.later(db).await.map(|()| true);
    }
    Ok(added.scalar_opt::<bool>(db).await?.is_some())
}

pub async fn take(db: &Db, queues: &[String], lease: i64) -> Result<Option<Job>, Error> {
    let t = db.now();
    let until = t + lease;
    sql!("UPDATE stroma_jobs SET state = 'running', attempt = attempt + 1, turn = turn + 1, run_at = {until} WHERE id = (SELECT id FROM stroma_jobs WHERE queue IN ({queues}) AND state <> 'failed' AND run_at <= {t} ORDER BY priority, run_at, id LIMIT 1")
        .and_if(db.dialect() == Dialect::Postgres, || sql!("FOR UPDATE SKIP LOCKED"))
        .and(sql!(") RETURNING id, queue, kind, args, attempt, max_attempts, turn"))
        .opt(db)
        .await
}

// `turn` proves that the job is still ours: if the lease ended, another worker has a higher one. `attempt` cannot, since `retry_failed` starts it again...

pub async fn renew(db: &Db, job: &Job, lease: i64) -> Result<bool, Error> {
    let until = db.now() + lease;
    Ok(sql!("UPDATE stroma_jobs SET run_at = {until} WHERE id = {job.id} AND state = 'running' AND turn = {job.turn}").exec(db).await? > 0)
}

pub async fn done(db: &Db, job: &Job) -> Result<(), Error> {
    sql!("DELETE FROM stroma_jobs WHERE id = {job.id} AND state = 'running' AND turn = {job.turn}").exec(db).await.map(drop)
}

pub async fn put_back(db: &Db, job: &Job, wait: Option<i64>, why: &str) -> Result<bool, Error> {
    let state = if wait.is_some() { "waiting" } else { "failed" };
    let at = db.now() + wait.unwrap_or(0);
    sql!("UPDATE stroma_jobs SET state = {state}, run_at = {at}, error = {why} WHERE id = {job.id} AND state = 'running' AND turn = {job.turn}")
        .exec(db)
        .await
        .map(|n| n > 0)
}

pub async fn counts(db: &Db) -> Result<Counts, Error> {
    let mut out = Counts::default();
    for (state, n) in sql!("SELECT state, count(*) FROM stroma_jobs GROUP BY state").all::<(String, i64)>(db).await? {
        match state.as_str() {
            "waiting" => out.waiting = n,
            "running" => out.running = n,
            _ => out.failed = n,
        }
    }
    Ok(out)
}

pub async fn retry_failed(db: &Db) -> Result<i64, Error> {
    let t = db.now();
    // Of several failed ones with the same key, only the newest comes back...
    let n = sql!("UPDATE stroma_jobs SET state = 'waiting', attempt = 0, run_at = {t} WHERE state = 'failed' AND (unique_key IS NULL OR NOT EXISTS (SELECT 1 FROM stroma_jobs AS o WHERE o.unique_key = stroma_jobs.unique_key AND (o.state <> 'failed' OR o.id > stroma_jobs.id)))")
        .exec(db)
        .await?;
    Ok(n as i64)
}

/// Whether this process is the one that adds the repeated job `name` this time.
pub async fn claim(db: &Db, name: &str, next: i64) -> Result<bool, Error> {
    let t = db.now();
    sql!("INSERT INTO stroma_schedule (name, next_at) VALUES ({name}, {next}) ON CONFLICT DO NOTHING").exec(db).await?;
    Ok(sql!("UPDATE stroma_schedule SET next_at = {next} WHERE name = {name} AND next_at <= {t}").exec(db).await? > 0)
}
