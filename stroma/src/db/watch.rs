//! Which queries a piece of work makes, and how long each one takes.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// One query that ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// Its text, on one line. The values are not in it.
    pub sql: String,
    /// How long it took, with the wait for a connection.
    pub took: Duration,
}

tokio::task_local! {
    static SEEN: Arc<Mutex<Vec<Seen>>>;
}

/// Runs `f` and says which queries it made, in the order in which they ended. What it leaves running in another task is not counted.
///
/// ```
/// # async fn e(db: stroma::Db) -> Result<(), stroma::db::Error> {
/// use stroma::{db, sql};
/// let (n, seen) = db::watch(sql!("SELECT 1").scalar::<i64>(&db)).await;
/// assert_eq!((n?, seen.len()), (1, 1));
/// # Ok(()) }
/// ```
pub async fn watch<F: Future>(f: F) -> (F::Output, Vec<Seen>) {
    let seen = Arc::<Mutex<Vec<Seen>>>::default();
    let out = SEEN.scope(seen.clone(), f).await;
    let seen = std::mem::take(&mut *seen.lock().unwrap_or_else(PoisonError::into_inner));
    (out, seen)
}

/// Writes down one query when it is let go. Without `watch` it does nothing.
pub(super) struct Timer(Option<Box<(Instant, String)>>);

pub(super) fn timer(sql: &str) -> Timer {
    let on = SEEN.try_with(|_| ()).is_ok();
    Timer(on.then(|| Box::new((Instant::now(), sql.split_whitespace().collect::<Vec<_>>().join(" ")))))
}

impl Drop for Timer {
    fn drop(&mut self) {
        let Some(it) = self.0.take() else { return };
        let (start, sql) = *it;
        let _ = SEEN.try_with(|s| s.lock().unwrap_or_else(PoisonError::into_inner).push(Seen { sql, took: start.elapsed() }));
    }
}

/// The same queries for a person: how many there were, and each text once with its times, the slowest first.
pub(crate) fn summary(seen: &[Seen]) -> String {
    let ms = |d: Duration| format!("{:.1} ms", d.as_secs_f64() * 1000.0);
    let mut each: Vec<(&str, u32, Duration)> = vec![];
    for s in seen {
        match each.iter_mut().find(|e| e.0 == s.sql) {
            Some(e) => (e.1, e.2) = (e.1 + 1, e.2 + s.took),
            None => each.push((&s.sql, 1, s.took)),
        }
    }
    each.sort_by_key(|e| std::cmp::Reverse(e.2));
    let mut out = format!("{} {}, {} en la base", seen.len(), if seen.len() == 1 { "consulta" } else { "consultas" }, ms(seen.iter().map(|s| s.took).sum()));
    for (sql, n, took) in each {
        out += &format!("\n  {:>9}  {}{sql}", ms(took), if n > 1 { format!("{n} veces  ") } else { String::new() });
    }
    out
}
