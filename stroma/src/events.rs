//! Events: a module says what happened, and others react without it knowing them.
//! Broadcasts: a short message that reaches every process, and that nobody keeps.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::Problem;
use crate::db::{self, Db};
use crate::sql;

type Listen = Arc<dyn Fn(Arc<dyn Any + Send + Sync>, Db) -> Pin<Box<dyn Future<Output = Result<(), Problem>> + Send>> + Send + Sync>;

/// Who reacts to what. Build it once in `main` and give it to the modules that speak. Any type is an event.
#[derive(Clone, Default)]
pub struct Events {
    listeners: HashMap<TypeId, Vec<Listen>>,
}

impl Events {
    /// Nobody listens yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// `f` runs each time that someone emits an `E`, with the `Db` of who emitted it: in the same transaction.
    /// Leave slow work to a job, with `Queue::sql(&tx)`.
    pub fn on<E, F, Fut>(mut self, f: F) -> Self
    where
        E: Send + Sync + 'static,
        F: Fn(Arc<E>, Db) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), Problem>> + Send + 'static,
    {
        let f = Arc::new(f);
        let l: Listen = Arc::new(move |e, db| match e.downcast::<E>() {
            Ok(e) => Box::pin(f(e, db)),
            Err(_) => Box::pin(async { Ok(()) }),
        });
        self.listeners.entry(TypeId::of::<E>()).or_default().push(l);
        self
    }

    /// Tells every listener, in the order they were added, before going on.
    /// When one fails, `emit` fails too, and inside a transaction that undoes everything.
    pub async fn emit<E: Send + Sync + 'static>(&self, db: &Db, event: E) -> Result<(), Problem> {
        let event: Arc<dyn Any + Send + Sync> = Arc::new(event);
        for l in self.listeners.get(&TypeId::of::<E>()).into_iter().flatten() {
            l(event.clone(), db.clone()).await?;
        }
        Ok(())
    }
}

/// A broadcast that arrived.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Where it was said.
    pub channel: String,
    /// What was said.
    pub text: String,
}

/// The most bytes that one broadcast carries. PostgreSQL does not take more.
pub const MAX_MESSAGE: usize = 7_500;

/// The broadcast could not leave.
#[derive(Debug, Clone, thiserror::Error)]
pub enum BusError {
    /// Send where to read it instead of the whole text.
    #[error("el aviso pasa de {MAX_MESSAGE} bytes")]
    TooLong,
    /// Nobody answered.
    #[error("el aviso no salió: {0}")]
    Unavailable(String),
}
impl From<db::Error> for BusError {
    fn from(e: db::Error) -> Self {
        Self::Unavailable(e.to_string())
    }
}
impl From<BusError> for Problem {
    fn from(e: BusError) -> Self {
        match e {
            BusError::TooLong => Self::new(413, "El mensaje es demasiado largo."),
            e => Self::internal(e),
        }
    }
}

/// Sends and receives broadcasts. Cloning it is cheap.
#[derive(Clone)]
pub struct Bus {
    here: broadcast::Sender<Message>,
    way: Way,
    // The task that listens lives as long as someone has the bus...
    _ear: Option<Arc<tokio_util::task::AbortOnDropHandle<()>>>,
}

#[derive(Clone)]
enum Way {
    Memory,
    Postgres(Db),
    #[cfg(feature = "redis")]
    Redis(crate::redis::Redis),
}

impl Bus {
    /// Only inside this process.
    pub fn memory() -> Self {
        Self { here: broadcast::channel(4096).0, way: Way::Memory, _ear: None }
    }

    /// Through PostgreSQL, to every process that uses this database. With SQLite there is only one process, and it stays inside.
    pub fn sql(db: &Db) -> Self {
        let Some(pg) = db.postgres() else { return Self::memory() };
        Self::listening(Way::Postgres(db.clone()), move |out| {
            let pg = pg.clone();
            async move {
                let mut l = pg.listen("stroma_bus").await.map_err(|e| e.to_string())?;
                loop {
                    let n = l.recv().await.map_err(|e| e.to_string())?;
                    if let Ok(m) = serde_json::from_str(&n) {
                        let _ = out.send(m);
                    }
                }
            }
        })
    }

    /// Through Redis, to every process with the same prefix.
    #[cfg(feature = "redis")]
    pub fn redis(redis: &crate::redis::Redis) -> Self {
        use futures_util::StreamExt;
        let r = redis.clone();
        Self::listening(Way::Redis(redis.clone()), move |out| {
            let r = r.clone();
            async move {
                let mut p = r.subscribe(&r.key("bus")).await.map_err(|e| e.to_string())?;
                let mut said = p.on_message();
                while let Some(m) = said.next().await {
                    if let Ok(m) = m.get_payload::<String>().map_err(|e| e.to_string()).and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string())) {
                        let _ = out.send(m);
                    }
                }
                Err("se cortó la conexión".into())
            }
        })
    }

    /// Keeps an ear open. If it breaks it tries again every second, and what was said meanwhile is lost.
    fn listening<F, Fut>(way: Way, ear: F) -> Self
    where
        F: Fn(broadcast::Sender<Message>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        let here = broadcast::channel(4096).0;
        let out = here.clone();
        let task = tokio::spawn(async move {
            loop {
                if let Err(e) = ear(out.clone()).await {
                    tracing::warn!("los avisos dejaron de llegar: {e}");
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        Self { here, way, _ear: Some(Arc::new(tokio_util::task::AbortOnDropHandle::new(task))) }
    }

    /// The same bus speaking inside a transaction: with PostgreSQL, what it says leaves only if the transaction stays.
    pub fn within(&self, tx: &Db) -> Self {
        let mut b = self.clone();
        if let Way::Postgres(db) = &mut b.way {
            *db = tx.clone();
        }
        b
    }

    /// Says a value of yours as JSON in `channel`, to every process, which is what `vivo.ts` of the islands reads.
    pub async fn publish_json(&self, channel: &str, value: &impl Serialize) -> Result<(), BusError> {
        let text = serde_json::to_string(value).map_err(|e| BusError::Unavailable(e.to_string()))?;
        self.publish(channel, &text).await
    }

    /// Says `text` in `channel`, to every process.
    pub async fn publish(&self, channel: &str, text: &str) -> Result<(), BusError> {
        let m = Message { channel: channel.into(), text: text.into() };
        let packed = serde_json::to_string(&m).map_err(|e| BusError::Unavailable(e.to_string()))?;
        if packed.len() > MAX_MESSAGE {
            return Err(BusError::TooLong);
        }
        match &self.way {
            Way::Memory => drop(self.here.send(m)),
            Way::Postgres(db) => drop(sql!("SELECT pg_notify('stroma_bus', {packed})").exec(db).await?),
            #[cfg(feature = "redis")]
            Way::Redis(r) => redis::cmd("PUBLISH")
                .arg(r.key("bus"))
                .arg(packed)
                .query_async(&mut r.connection())
                .await
                .map_err(|e: redis::RedisError| BusError::Unavailable(e.to_string()))?,
        }
        Ok(())
    }

    /// Everything said from now on.
    pub fn listen(&self) -> broadcast::Receiver<Message> {
        self.here.subscribe()
    }
}
