//! WebSockets: a normal route accepts them, so its guard and its path work as in any other.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::extract::FromRequestParts;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message as Frame, Utf8Bytes, WebSocket, WebSocketUpgrade, close_code};
use axum::http::request::Parts;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use tokio::sync::{Notify, broadcast, mpsc};

use crate::Problem;
use crate::events::Bus;
use crate::program::Stop;

/// What your application does with its connections. `Data` is what the route knew about each one, such as who it is.
pub trait Gateway: Send + Sync + 'static {
    /// What the route says about a connection.
    type Data: Send + Sync + 'static;
    /// Someone came in. Usually it joins a room here.
    fn opened(&self, client: &Client<Self::Data>) -> impl Future<Output = ()> + Send;
    /// Someone said something. The next message of the same client waits for this one.
    fn message(&self, client: &Client<Self::Data>, text: String) -> impl Future<Output = ()> + Send;
    /// Someone left.
    fn closed(&self, _client: &Client<Self::Data>) -> impl Future<Output = ()> + Send {
        async {}
    }
}

/// A request that asks for a WebSocket. Take it with `#[extract]` and give it to `Hub::accept`.
pub struct Upgrade {
    up: WebSocketUpgrade,
    origin: Option<HeaderValue>,
    pass: Option<Pass>,
}

impl<S: Send + Sync> FromRequestParts<S> for Upgrade {
    type Rejection = WebSocketUpgradeRejection;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let up = WebSocketUpgrade::from_request_parts(parts, state).await?;
        Ok(Self { up, origin: parts.headers.get(header::ORIGIN).cloned(), pass: parts.extensions.get().cloned() })
    }
}

/// How to know, later, whether a connection may stay open. The doors of `auth` leave one, so changing a password, signing out,
/// deleting a token or losing a permission ends what was open. A guard of your own can put one in the extensions of the request.
#[derive(Clone)]
pub struct Pass(Arc<dyn Fn() -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync>, bool);

impl Pass {
    /// `still` runs with each ping, and the connection ends when it says `false`. When it cannot know, it should say `true`:
    /// a database that rests for a moment must not throw everybody out.
    pub fn new<F, Fut>(still: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = bool> + Send + 'static,
    {
        Self(Arc::new(move || Box::pin(still())), false)
    }
    /// The door already saw that the page is of this site, which may have several addresses.
    pub(crate) fn seen_home(mut self, yes: bool) -> Self {
        self.1 = yes;
        self
    }
}

/// The limits of a hub.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Connections at the same time. 10,000 at first.
    pub clients: usize,
    /// Bytes of one message. 64 KiB at first.
    pub message: usize,
    /// Bytes that may wait for a slow client. Past that, it is disconnected. 1 MiB at first.
    pub waiting: usize,
    /// Between two pings, and between two looks at whether the person may still be here. A client silent for more than twice this is gone. 30 seconds at first.
    pub ping: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { clients: 10_000, message: 65_536, waiting: 1_048_576, ping: Duration::from_secs(30) }
    }
}

/// The way out to one connection.
struct Line {
    out: mpsc::UnboundedSender<Utf8Bytes>,
    waiting: AtomicUsize,
    limit: usize,
    // Holds the code to say goodbye with...
    end: Mutex<Option<u16>>,
    bell: Notify,
}

impl Line {
    fn send(&self, text: Utf8Bytes) {
        if self.waiting.fetch_add(text.len(), Ordering::Relaxed) + text.len() > self.limit {
            return self.finish(close_code::AGAIN);
        }
        let _ = self.out.send(text);
    }
    fn finish(&self, code: u16) {
        held(&self.end).get_or_insert(code);
        self.bell.notify_one();
    }
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Rooms {
    lines: HashMap<u64, Arc<Line>>,
    rooms: HashMap<String, HashSet<u64>>,
}

struct Inner {
    bus: Bus,
    limits: Limits,
    rooms: Mutex<Rooms>,
    claimed: AtomicUsize,
    next: AtomicU64,
    stop: Stop,
    gone: Notify,
}

/// A place is held from the handshake until the connection ends, even if the upgrade fails.
struct Slot(Arc<Inner>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.claimed.fetch_sub(1, Ordering::Release);
    }
}

/// Every open connection of this process. Cloning it is cheap.
///
/// To speak to a whole room from any route, job or process, use `Bus::publish(room, text)`.
#[derive(Clone)]
pub struct Hub(Arc<Inner>);

/// One connected person or program.
pub struct Client<D> {
    /// Its number in this process.
    pub id: u64,
    /// What the route said about it.
    pub data: D,
    line: Arc<Line>,
    hub: Hub,
}

impl<D> Client<D> {
    /// Sends something to this client.
    pub fn send(&self, text: impl Into<String>) {
        self.line.send(text.into().into());
    }
    /// From now on it receives what is published to `room`.
    pub fn join(&self, room: &str) {
        held(&self.hub.0.rooms).rooms.entry(room.into()).or_default().insert(self.id);
    }
    /// It no longer receives what is published to `room`.
    pub fn leave(&self, room: &str) {
        let mut r = held(&self.hub.0.rooms);
        if let Some(all) = r.rooms.get_mut(room) {
            all.remove(&self.id);
            if all.is_empty() {
                r.rooms.remove(room);
            }
        }
    }
    /// Ends the connection.
    pub fn close(&self) {
        self.line.finish(close_code::NORMAL);
    }
}

impl Hub {
    /// Rooms that hear `bus`. Give `run` to `Program::task`.
    pub fn new(bus: &Bus, limits: Limits) -> Self {
        Self(Arc::new(Inner {
            bus: bus.clone(),
            limits,
            rooms: Mutex::default(),
            claimed: AtomicUsize::new(0),
            next: AtomicU64::new(1),
            stop: Stop::new(),
            gone: Notify::new(),
        }))
    }

    fn reserve(&self) -> Option<Slot> {
        let me = &self.0;
        let mut used = me.claimed.load(Ordering::Relaxed);
        loop {
            if me.stop.is_cancelled() || used >= me.limits.clients {
                return None;
            }
            match me.claimed.compare_exchange_weak(used, used + 1, Ordering::AcqRel, Ordering::Relaxed) {
                Ok(_) => return Some(Slot(me.clone())),
                Err(actual) => used = actual,
            }
        }
    }

    /// How many are connected.
    pub fn clients(&self) -> usize {
        held(&self.0.rooms).lines.len()
    }

    /// Answers a `GET` route by opening the connection. `origin` is the address of your site, and a page from another one is refused
    /// (behind a door of `auth`, `Rules::also` adds addresses):
    /// browsers send the cookie of the person from any page. Behind a door of `auth`, it ends with code 1008 when the person loses the access.
    pub fn accept<G: Gateway>(&self, up: Upgrade, origin: &str, gateway: Arc<G>, data: G::Data) -> Response {
        let Upgrade { up, origin: from, pass } = up;
        if from.is_some_and(|o| o != origin) && !pass.as_ref().is_some_and(|p| p.1) {
            return Problem::new(403, "La conexión viene de otro sitio.").into_response();
        }
        let Some(slot) = self.reserve() else {
            return Problem::new(503, "No caben más conexiones. Intenta en un momento.").into_response();
        };
        let hub = self.clone();
        let max = self.0.limits.message;
        up.max_message_size(max).max_frame_size(max).on_upgrade(move |socket| hub.attend(socket, gateway, data, pass, slot))
    }

    async fn attend<G: Gateway>(self, mut socket: WebSocket, gateway: Arc<G>, data: G::Data, pass: Option<Pass>, _slot: Slot) {
        let me = &self.0;
        let id = me.next.fetch_add(1, Ordering::Relaxed);
        let (out, mut inbox) = mpsc::unbounded_channel::<Utf8Bytes>();
        let line = Arc::new(Line { out, waiting: AtomicUsize::new(0), limit: me.limits.waiting, end: Mutex::new(None), bell: Notify::new() });
        held(&me.rooms).lines.insert(id, line.clone());
        let client = Client { id, data, line: line.clone(), hub: self.clone() };
        gateway.opened(&client).await;

        let mut ping = tokio::time::interval(me.limits.ping);
        ping.tick().await;
        let mut silent = 0;
        let code = loop {
            if let Some(code) = *held(&line.end) {
                break Some(code);
            }
            tokio::select! {
                () = me.stop.cancelled() => break Some(close_code::AWAY),
                () = line.bell.notified() => {}
                Some(text) = inbox.recv() => {
                    let n = text.len();
                    // A client that stopped reading must not hold this task forever...
                    match tokio::time::timeout(me.limits.ping, socket.send(Frame::Text(text))).await {
                        Ok(Ok(())) => drop(line.waiting.fetch_sub(n, Ordering::Relaxed)),
                        _ => break None,
                    }
                }
                _ = ping.tick() => {
                    silent += 1;
                    if silent > 2 || socket.send(Frame::Ping(Default::default())).await.is_err() {
                        break None;
                    }
                    if let Some(p) = &pass
                        && tokio::time::timeout(me.limits.ping, (p.0)()).await == Ok(false)
                    {
                        break Some(close_code::POLICY);
                    }
                }
                got = socket.recv() => {
                    silent = 0;
                    match got {
                        Some(Ok(Frame::Text(t))) => gateway.message(&client, t.to_string()).await,
                        Some(Ok(Frame::Binary(_))) => break Some(close_code::UNSUPPORTED),
                        Some(Ok(Frame::Close(_))) | None => break None,
                        Some(Ok(_)) => {}
                        Some(Err(e)) => break Some(if e.to_string().contains("too") { close_code::SIZE } else { close_code::PROTOCOL }),
                    }
                }
            }
        };
        {
            let mut r = held(&me.rooms);
            r.lines.remove(&id);
            r.rooms.retain(|_, all| {
                all.remove(&id);
                !all.is_empty()
            });
        }
        if let Some(code) = code {
            let _ = tokio::time::timeout(Duration::from_secs(5), async {
                // What was said before the goodbye still arrives, unless the client was too slow for it...
                if code != close_code::AGAIN && code != close_code::POLICY {
                    while let Ok(text) = inbox.try_recv() {
                        socket.send(Frame::Text(text)).await?;
                    }
                }
                socket.send(Frame::Close(Some(CloseFrame { code, reason: Utf8Bytes::default() }))).await?;
                // Waits for the client to say goodbye too, so that the code is not lost...
                while socket.recv().await.is_some_and(|r| r.is_ok()) {}
                Ok::<_, axum::Error>(())
            })
            .await;
        }
        gateway.closed(&client).await;
        me.gone.notify_waiters();
    }

    /// Hands out what the bus says until `stop`, and then says goodbye to everyone.
    pub async fn run(self, stop: Stop) {
        let me = &self.0;
        let mut ear = me.bus.listen();
        while let Some(said) = stop.run_until_cancelled(ear.recv()).await {
            match said {
                Ok(m) => {
                    let text = Utf8Bytes::from(m.text);
                    let r = held(&me.rooms);
                    for line in r.rooms.get(&m.channel).into_iter().flatten().filter_map(|id| r.lines.get(id)) {
                        line.send(text.clone());
                    }
                }
                Err(broadcast::error::RecvError::Lagged(n)) => tracing::warn!("se perdieron {n} avisos: llegan más rápido de lo que salen"),
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
        me.stop.cancel();
        while self.clients() > 0 {
            let _ = tokio::time::timeout(Duration::from_millis(100), me.gone.notified()).await;
        }
    }
}
