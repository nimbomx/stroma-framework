//! One connection to PostgreSQL: how it opens, and how it asks.

use std::collections::HashMap;
use std::error::Error as _;
use std::future::poll_fn;
use std::path::Path;
use std::pin::pin;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::BytesMut;
use futures_util::TryStreamExt;
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep};
use tokio_postgres::config::SslMode;
use tokio_postgres::error::SqlState;
use tokio_postgres::types::{IsNull, ToSql, Type, to_sql_checked};
use tokio_postgres::{AsyncMessage, Client, Config, Connection, Error as PgError, Row, Socket, Statement};
use tokio_postgres_rustls::MakeRustlsConnect;

use super::query::{Kind, Value};
use super::{Error, Options};

/// The statements that one connection remembers. A program with more than these writes its SQL by hand each time, and starts over.
const REMEMBERED: usize = 500;

type Wire = Connection<Socket, <MakeRustlsConnect as tokio_postgres::tls::MakeTlsConnect<Socket>>::Stream>;

/// Opens connections.
pub(super) struct Maker {
    pub(super) to: Config,
    /// `sslmode` and `sslrootcert`, as the address says them.
    pub(super) ssl: [Option<String>; 2],
    tls: MakeRustlsConnect,
    pub(super) wait: Duration,
}

impl Maker {
    pub(super) fn new(url: &str, o: &Options) -> Result<Self, Error> {
        // The reason never repeats the address, which carries a password...
        let bad = |why: &str| Error::Failed(format!("la dirección de la base no es válida{why}"));
        let (url, mode, root) = tls_of(url);
        let mut to = Config::from_str(&url).map_err(|_| bad(""))?;
        match mode.as_deref() {
            None | Some("prefer" | "allow") => to.ssl_mode(SslMode::Prefer),
            Some("disable") => to.ssl_mode(SslMode::Disable),
            Some("require" | "verify-ca" | "verify-full") => to.ssl_mode(SslMode::Require),
            Some(_) => return Err(bad(": `sslmode` es disable, prefer, require o verify-full")),
        };
        if !o.schema.is_empty() {
            let more = format!("{} -c search_path={}", to.get_options().unwrap_or(""), o.schema.replace('\\', "\\\\").replace(' ', "\\ "));
            to.options(more.trim());
        }
        if to.get_connect_timeout().is_none() {
            to.connect_timeout(o.wait);
        }
        // A network that dies in silence is noticed in about a minute, not in two hours...
        to.keepalives_idle(Duration::from_secs(30)).keepalives_interval(Duration::from_secs(10)).keepalives_retries(3);
        // A certificate that you name is one to check, also with `require`, as in libpq...
        let check = matches!(mode.as_deref(), Some("verify-ca" | "verify-full")) || root.is_some();
        let tls = tls(check, root.as_deref()).map_err(|e| bad(&format!(": {e}")))?;
        Ok(Self { to, ssl: [mode, root], tls: MakeRustlsConnect::new(tls), wait: o.wait })
    }

    /// The same server, in another database.
    pub(super) fn at(&self, base: &str) -> Self {
        let mut to = self.to.clone();
        to.dbname(base);
        Self { to, ssl: self.ssl.clone(), tls: self.tls.clone(), wait: self.wait }
    }

    /// A server that is starting refuses at first, so it tries again until the time ends.
    pub(super) async fn wire(&self) -> Result<(Client, Wire), PgError> {
        let (end, mut pause) = (Instant::now() + self.wait, Duration::from_millis(20));
        loop {
            match Box::pin(self.to.connect(self.tls.clone())).await {
                Err(e) if starting(&e) && Instant::now() + pause < end => sleep(pause).await,
                r => return r,
            }
            pause = (pause * 2).min(Duration::from_millis(500));
        }
    }

    /// A connection that answers from its own task.
    pub(super) async fn client(&self) -> Result<Client, PgError> {
        let (client, wire) = self.wire().await?;
        tokio::spawn(async move {
            if let Err(e) = wire.await {
                tracing::debug!("se cerró una conexión con PostgreSQL: {}", reason(&e));
            }
        });
        Ok(client)
    }
}

/// Takes out of the address what `tokio_postgres` does not read: `sslmode` and `sslrootcert`.
fn tls_of(url: &str) -> (String, Option<String>, Option<String>) {
    let Some((base, query)) = url.split_once('?') else { return (url.into(), None, None) };
    let (mut mode, mut root, mut rest) = (None, None, vec![]);
    for part in query.split('&').filter(|p| !p.is_empty()) {
        match crate::http::pairs(part.as_bytes()).pop() {
            Some((k, v)) if k == "sslmode" => mode = Some(v),
            Some((k, v)) if k == "sslrootcert" => root = Some(v),
            _ => rest.push(part),
        }
    }
    let url = if rest.is_empty() { base.into() } else { format!("{base}?{}", rest.join("&")) };
    (url, mode, root)
}

fn tls(check: bool, root: Option<&str>) -> Result<ClientConfig, String> {
    let how = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let b = ClientConfig::builder_with_provider(how.clone()).with_safe_default_protocol_versions().map_err(|e| e.to_string())?;
    if !check {
        return Ok(b.dangerous().with_custom_certificate_verifier(Arc::new(Unchecked(how))).with_no_client_auth());
    }
    let mut roots = RootCertStore::empty();
    match root {
        Some(p) => {
            for c in CertificateDer::pem_file_iter(Path::new(p)).map_err(|e| format!("sslrootcert: {e}"))? {
                roots.add(c.map_err(|e| format!("sslrootcert: {e}"))?).map_err(|e| format!("sslrootcert: {e}"))?;
            }
        }
        None => drop(roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs)),
    }
    let v = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), how).build().map_err(|e| e.to_string())?;
    Ok(b.with_webpki_verifier(v).with_no_client_auth())
}

/// `prefer` and `require` hide the traffic but do not check who answers, as in every client of PostgreSQL. `verify-full` does.
#[derive(Debug)]
struct Unchecked(Arc<CryptoProvider>);

impl ServerCertVerifier for Unchecked {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// The server is not listening yet, or says that it is still starting.
fn starting(e: &PgError) -> bool {
    let refused = |e: &std::io::Error| e.kind() == std::io::ErrorKind::ConnectionRefused;
    e.code() == Some(&SqlState::CANNOT_CONNECT_NOW) || e.source().and_then(|s| s.downcast_ref()).is_some_and(refused)
}

/// What failed, with its cause, which `tokio_postgres` leaves out.
pub(super) fn reason(e: &PgError) -> String {
    match (e.as_db_error(), e.source()) {
        (Some(d), _) => format!("{} {}", d.code().code(), d.message()),
        (None, Some(why)) => format!("{e}: {why}"),
        (None, None) => e.to_string(),
    }
}

impl From<PgError> for Error {
    fn from(e: PgError) -> Self {
        match e.as_db_error() {
            Some(d) if *d.code() == SqlState::UNIQUE_VIOLATION => Self::Unique(d.constraint().unwrap_or(d.message()).into()),
            Some(d) if *d.code() == SqlState::FOREIGN_KEY_VIOLATION => Self::Reference(d.constraint().unwrap_or("").into()),
            Some(d) if *d.code() == SqlState::EXCLUSION_VIOLATION => Self::Overlap(d.constraint().unwrap_or("").into()),
            Some(d) if *d.code() == SqlState::CHECK_VIOLATION => Self::Check(d.constraint().unwrap_or("").into()),
            _ => Self::Failed(reason(&e)),
        }
    }
}

/// If the connection can be used again after `r`: the server answered, and is not shutting down.
pub(super) fn ready<T>(r: &Result<T, PgError>) -> bool {
    match r {
        Ok(_) => true,
        Err(e) => e.code().is_some_and(|c| !c.code().starts_with("57P")),
    }
}

/// The rows, and how many the statement touched.
pub(super) type Done = (Vec<Row>, u64);

/// A connection and the statements that it already prepared. Several questions can travel at the same time, and the answers come in order.
pub(super) struct Conn {
    pub(super) client: Client,
    known: Mutex<HashMap<Box<str>, Statement>>,
    pub(super) born: Instant,
}

impl Conn {
    pub(super) fn new(client: Client) -> Self {
        Self { client, known: Mutex::default(), born: Instant::now() }
    }

    /// Waits until the server has answered everything that was asked before.
    pub(super) async fn settle(&self) -> Result<(), PgError> {
        self.client.check_connection().await
    }

    pub(super) async fn statement(&self, sql: &str, values: &[Value]) -> Result<Statement, PgError> {
        let known = || self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(s) = known().get(sql)
            && s.params().iter().eq(values.iter().map(kind))
        {
            return Ok(s.clone());
        }
        let types: Vec<Type> = values.iter().map(|v| kind(v).clone()).collect();
        let s = self.client.prepare_typed(sql, &types).await?;
        let mut all = known();
        if all.len() >= REMEMBERED {
            all.clear();
        }
        all.insert(sql.into(), s.clone());
        Ok(s)
    }

    /// Prepares everything again from here on.
    pub(super) fn forget(&self) {
        self.known.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Sends a statement that is ready, and gathers its answer.
    pub(super) async fn send(&self, s: &Statement, values: &[Value]) -> Result<Done, PgError> {
        let mut rows = pin!(self.client.query_raw(s, values).await?);
        let mut all = Vec::new();
        while let Some(r) = rows.try_next().await? {
            all.push(r);
        }
        Ok((all, rows.rows_affected().unwrap_or(0)))
    }

    /// Runs one statement. `again` allows a second try when the table changed since it was prepared: PostgreSQL refuses it before running it,
    /// and inside a transaction that already ruined everything.
    pub(super) async fn run(&self, sql: &str, values: &[Value], mut again: bool) -> Result<Done, PgError> {
        loop {
            let s = self.statement(sql, values).await?;
            match self.send(&s, values).await {
                Err(e) if stale(&e) => {
                    self.known.lock().unwrap_or_else(PoisonError::into_inner).remove(sql);
                    if !std::mem::take(&mut again) {
                        return Err(e);
                    }
                }
                r => return r,
            }
        }
    }
}

/// The statement was prepared before a migration, or somebody else deleted it.
fn stale(e: &PgError) -> bool {
    e.as_db_error().is_some_and(|d| {
        *d.code() == SqlState::INVALID_SQL_STATEMENT_NAME || (*d.code() == SqlState::FEATURE_NOT_SUPPORTED && d.routine() == Some("RevalidateCachedQuery"))
    })
}

fn kind(v: &Value) -> &'static Type {
    match v {
        Value::Null(Kind::Int) | Value::Int(_) => &Type::INT8,
        Value::Null(Kind::Int4) | Value::Int4(_) => &Type::INT4,
        Value::Null(Kind::Int2) | Value::Int2(_) => &Type::INT2,
        Value::Null(Kind::Real) | Value::Real(_) => &Type::FLOAT8,
        Value::Null(Kind::Text) | Value::Text(_) => &Type::TEXT,
        Value::Null(Kind::Bool) | Value::Bool(_) => &Type::BOOL,
        Value::Null(Kind::Bytes) | Value::Bytes(_) => &Type::BYTEA,
        Value::Null(Kind::Json) | Value::Json(_) => &Type::JSONB,
        Value::Null(Kind::Uuid) | Value::Uuid(_) => &Type::UUID,
        Value::Null(Kind::Timestamp) | Value::Timestamp(_) => &Type::TIMESTAMPTZ,
        Value::Null(Kind::DateTime) | Value::DateTime(_) => &Type::TIMESTAMP,
        Value::Null(Kind::Date) | Value::Date(_) => &Type::DATE,
        Value::Null(Kind::Time) | Value::Time(_) => &Type::TIME,
        // `Query::ready` opened them...
        Value::List(_) => &Type::UNKNOWN,
    }
}

impl ToSql for Value {
    fn to_sql(&self, ty: &Type, out: &mut BytesMut) -> Result<IsNull, Box<dyn std::error::Error + Sync + Send>> {
        match self {
            Self::Null(_) => Ok(IsNull::Yes),
            Self::Int(x) => x.to_sql(ty, out),
            Self::Int4(x) => x.to_sql(ty, out),
            Self::Int2(x) => x.to_sql(ty, out),
            Self::Real(x) => x.to_sql(ty, out),
            Self::Text(x) => x.to_sql(ty, out),
            Self::Bool(x) => x.to_sql(ty, out),
            Self::Bytes(x) => x.to_sql(ty, out),
            Self::Json(x) => x.to_sql(ty, out),
            Self::Uuid(x) => x.to_sql(ty, out),
            Self::Timestamp(x) => x.to_sql(ty, out),
            Self::DateTime(x) => x.to_sql(ty, out),
            Self::Date(x) => x.to_sql(ty, out),
            Self::Time(x) => x.to_sql(ty, out),
            Self::List(_) => Err("una lista va en `IN ({lista})`".into()),
        }
    }
    fn accepts(_: &Type) -> bool {
        true
    }
    to_sql_checked!();
}

/// PostgreSQL itself, for what only it has. Each use opens a connection of its own, besides those of `Options::size`.
#[derive(Clone)]
pub struct Postgres(pub(super) Arc<Maker>);

impl Postgres {
    /// A connection of your own, with everything that `tokio_postgres` offers, such as `COPY`. It closes when you drop it.
    pub async fn connect(&self) -> Result<Client, Error> {
        Ok(self.0.client().await?)
    }

    /// Hears what `NOTIFY` says in `channel`.
    pub async fn listen(&self, channel: &str) -> Result<Listener, Error> {
        let (client, mut wire) = self.0.wire().await?;
        let (tx, heard) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(m) = poll_fn(|cx| wire.poll_message(cx)).await {
                match m {
                    Ok(AsyncMessage::Notification(n)) if tx.send(n.payload().to_string()).is_err() => return,
                    Ok(_) => {}
                    Err(e) => return tracing::debug!("se dejó de escuchar a PostgreSQL: {}", reason(&e)),
                }
            }
        });
        client.batch_execute(&format!("LISTEN \"{}\"", channel.replace('"', "\"\""))).await?;
        Ok(Listener { heard, _client: client })
    }
}

/// What arrives in a channel. It stops hearing when you drop it.
pub struct Listener {
    heard: mpsc::UnboundedReceiver<String>,
    _client: Client,
}

impl Listener {
    /// The next notice. It fails when the connection is lost, and what was said meanwhile does not come back.
    pub async fn recv(&mut self) -> Result<String, Error> {
        self.heard.recv().await.ok_or_else(|| Error::Failed("se cortó la conexión".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_says_how_to_hide_and_check() {
        let (url, mode, root) = tls_of("postgres://a:b@c/d?sslmode=verify-full&application_name=x%20y&sslrootcert=%2Fca.pem");
        assert_eq!((url.as_str(), mode.as_deref(), root.as_deref()), ("postgres://a:b@c/d?application_name=x%20y", Some("verify-full"), Some("/ca.pem")));
        let why = |u: &str| Maker::new(u, &Options::default()).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(why("postgres://a:secreta@c/d?sslmode=quizas").contains("sslmode"));
        assert!(why("postgres://a:secreta@c/d?sslmode=verify-full&sslrootcert=/no/existe").contains("sslrootcert"));
        assert!(!why("postgres://a:secreta@c:x/d").contains("secreta") && !why("postgres://a:secreta@c:x/d").is_empty());
        let m = Maker::new("postgres://a@c/d?sslmode=verify-full&options=-c%20jit%3Doff", &Options { schema: "x y".into(), ..Default::default() }).unwrap();
        assert_eq!((m.to.get_ssl_mode(), m.to.get_options()), (SslMode::Require, Some("-c jit=off -c search_path=x\\ y")));
    }
}
