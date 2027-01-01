//! The connection to Redis that the queue, the cache and the broadcasts share.

use redis::RedisError;
use redis::aio::{ConnectionManager, ConnectionManagerConfig};
use std::time::Duration;

/// One connection for the whole program, that opens again by itself. Cloning it is cheap.
#[derive(Clone)]
pub struct Redis {
    client: redis::Client,
    line: ConnectionManager,
    prefix: String,
}

impl Redis {
    /// `redis://host:6379/0`, or `rediss://` with TLS. `prefix` keeps apart the applications that share it.
    pub async fn open(url: &str, prefix: &str) -> Result<Self, RedisError> {
        let client = redis::Client::open(url)?;
        let c = ConnectionManagerConfig::new().set_response_timeout(Some(Duration::from_secs(5))).set_connection_timeout(Some(Duration::from_secs(5)));
        let line = client.get_connection_manager_with_config(c).await?;
        Ok(Self { client, line, prefix: prefix.into() })
    }

    /// The connection, for your own commands with the crate `redis`.
    pub fn connection(&self) -> ConnectionManager {
        self.line.clone()
    }

    /// `name` with the prefix of the application.
    pub fn key(&self, name: &str) -> String {
        format!("{}:{name}", self.prefix)
    }

    pub(crate) async fn subscribe(&self, channel: &str) -> Result<redis::aio::PubSub, RedisError> {
        let mut p = self.client.get_async_pubsub().await?;
        p.subscribe(channel).await?;
        Ok(p)
    }

    /// Why it cannot be used now, or nothing. For `App::health`.
    pub async fn problem(&self) -> Option<String> {
        redis::cmd("PING").query_async::<String>(&mut self.connection()).await.err().map(|e| format!("Redis no responde: {e}"))
    }
}
