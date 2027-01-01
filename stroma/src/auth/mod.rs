//! Accounts, passwords, sessions and tokens, with their guard, their API and their screens.

mod guard;
mod pages;
mod routes;
mod setup;

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};

use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use crate::db::{self, Db, Dialect, Migrations};
use crate::{Fail, Problem, Row, data, sql};

pub use guard::{PageGuard, SessionGuard};
pub use pages::Screens;
pub use routes::Api;
pub use setup::{First, Setup};

/// The ability to create accounts for others, for `Screens::accounts`.
pub const ACCOUNTS: &str = "cuentas";

const WINDOW: i64 = 900;
const MAX_TRIES: i64 = 5;
const DAY: i64 = 86_400;

/// Why an account operation did not happen.
#[derive(Debug, Clone, Fail)]
#[allow(missing_docs)]
pub enum Fault {
    #[fail(422, "Ya hay una cuenta con ese correo.")]
    EmailTaken,
    #[fail(422, "Escribe un correo válido.")]
    BadEmail,
    #[fail(422, "Usa entre {min} y 200 caracteres.")]
    WeakPassword { min: usize },
    #[fail(401, "El correo o la contraseña no son correctos.")]
    WrongPassword,
    #[fail(429, "Demasiados intentos. Espera 15 minutos.")]
    TooManyTries,
    #[fail(401, "La liga ya no sirve. Pide otra.")]
    BadKey,
    #[fail(404, "Esa cuenta no existe.")]
    NotFound,
    #[fail(409, "Tiene que quedar al menos una cuenta activa con el rol {role}.")]
    LastOne { role: String },
    #[fail(503, "Algo falló. Intenta de nuevo.")]
    Unavailable,
    #[fail(404, "La primera cuenta ya existe.")]
    AlreadySetUp,
    #[fail(401, "El token no es correcto.")]
    BadStart,
    #[fail(422, "Escribe el nombre, de hasta 100 letras.")]
    BadName,
    #[fail(422, "Esa contraseña guardada no tiene una forma que se pueda leer.")]
    BadHash,
    #[fail(409, "Ya hay una cuenta con ese número.")]
    NumberTaken,
    #[fail(409, "Todavía falta la primera cuenta de este sitio. Se crea en /setup.")]
    NotSetUp,
    /// Nobody set `Accounts::on_reset`, so a forgotten password has no way out.
    #[fail(503, "Este sitio todavía no puede mandar la liga. Pide una contraseña nueva a quien lo administra.")]
    NoDelivery,
}

impl From<db::Error> for Fault {
    fn from(e: db::Error) -> Self {
        // `Failed` is already in the log, with its query...
        if !matches!(e, db::Error::Failed(_)) {
            tracing::error!("cuentas: {e}");
            crate::command::note(format!("cuentas: {e}"));
        }
        Self::Unavailable
    }
}

impl Fault {
    /// The status that it gets through HTTP.
    pub fn status(&self) -> u16 {
        Problem::from(self.clone()).status
    }
}

/// The tables of the accounts. Add them to those of your application.
pub fn migrations() -> Migrations {
    Migrations::new("stroma.auth")
        .step(
            "accounts",
            "CREATE TABLE auth_users (
            id {id},
            email TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL,
            role TEXT NOT NULL,
            password TEXT NOT NULL,
            active {bool} NOT NULL DEFAULT TRUE,
            temporary {bool} NOT NULL DEFAULT FALSE,
            created_at {int} NOT NULL
        );
        CREATE TABLE auth_sessions (
            hash TEXT PRIMARY KEY,
            user_id {int} NOT NULL REFERENCES auth_users(id) ON DELETE CASCADE,
            expires_at {int} NOT NULL,
            confirmed_at {int} NOT NULL
        );
        CREATE INDEX auth_sessions_user ON auth_sessions (user_id);
        CREATE INDEX auth_sessions_expires ON auth_sessions (expires_at);
        CREATE TABLE auth_tries (email TEXT NOT NULL, at {int} NOT NULL);
        CREATE INDEX auth_tries_email ON auth_tries (email, at);
        CREATE TABLE auth_resets (
            hash TEXT PRIMARY KEY,
            user_id {int} NOT NULL REFERENCES auth_users(id) ON DELETE CASCADE,
            expires_at {int} NOT NULL
        );
        CREATE TABLE auth_tokens (
            id {id},
            hash TEXT NOT NULL UNIQUE,
            user_id {int} NOT NULL REFERENCES auth_users(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            abilities TEXT NOT NULL,
            created_at {int} NOT NULL,
            expires_at {int},
            used_at {int}
        );
        CREATE INDEX auth_tokens_user ON auth_tokens (user_id)",
        )
        .step(
            "credential_generation",
            "ALTER TABLE auth_users ADD COLUMN generation {int} NOT NULL DEFAULT 0;
         ALTER TABLE auth_sessions ADD COLUMN generation {int} NOT NULL DEFAULT 0;
         ALTER TABLE auth_tokens ADD COLUMN generation {int} NOT NULL DEFAULT 0;
         ALTER TABLE auth_resets ADD COLUMN generation {int} NOT NULL DEFAULT 0",
        )
        // Who already has accounts already had a first one...
        .step(
            "first_account",
            "CREATE TABLE auth_setup (id {int} PRIMARY KEY CHECK (id = 1), done_at {int} NOT NULL);
         INSERT INTO auth_setup (id, done_at) SELECT 1, min(created_at) FROM auth_users HAVING count(*) > 0",
        )
        .step("invited", "ALTER TABLE auth_users ADD COLUMN invited_at {int}")
}

/// Somebody who was invited and has not chosen a password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invited {
    /// Who.
    pub user: User,
    /// When the account was made, in seconds.
    pub at: i64,
    /// Until when the last key works. Nothing when it ended: `Accounts::password_key` gives another.
    pub until: Option<i64>,
}

/// What each application decides about its accounts.
///
/// ```
/// use stroma::auth::Rules;
/// Rules::new("https://tienda.example").role("dueño", &["ver", "borrar"]).role("cliente", &["ver"]).sign_up("cliente");
/// ```
#[derive(Debug, Clone)]
pub struct Rules {
    origin: String,
    roles: Vec<(String, Vec<String>)>,
    sign_up: Option<String>,
    min_password: usize,
    session_days: i64,
    cookie: String,
    also: Vec<Also>,
}

/// Says which other addresses are of this site too.
#[derive(Clone)]
struct Also(Arc<dyn Fn(&str) -> bool + Send + Sync>);
impl std::fmt::Debug for Also {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Also")
    }
}

impl Rules {
    /// `origin` is the public address. It decides if the cookie is secure and which pages may send changes.
    pub fn new(origin: &str) -> Self {
        Self {
            origin: origin.trim_end_matches('/').into(),
            roles: vec![],
            sign_up: None,
            min_password: 12,
            session_days: 14,
            cookie: String::new(),
            also: vec![],
        }
        .cookie("sesion")
    }
    /// What a role may do.
    pub fn role(mut self, name: &str, abilities: &[&str]) -> Self {
        self.roles.push((name.into(), abilities.iter().map(|s| s.to_string()).collect()));
        self
    }
    /// The role of a person who signs up alone. Without this, sign-up is closed.
    pub fn sign_up(mut self, role: &str) -> Self {
        self.sign_up = Some(role.into());
        self
    }
    /// 12 at first.
    pub fn min_password(mut self, n: usize) -> Self {
        self.min_password = n;
        self
    }
    /// How long a session lasts. 14 days at first.
    pub fn session_days(mut self, n: i64) -> Self {
        self.session_days = n;
        self
    }
    /// The name of the cookie. `sesion` at first. With https it travels as `__Host-sesion`: a browser only takes that name from this very
    /// address, so another site under the same domain cannot plant a session of its own.
    pub fn cookie(mut self, name: &str) -> Self {
        let host = if self.origin.starts_with("https://") && !name.starts_with("__") { "__Host-" } else { "" };
        self.cookie = format!("{host}{name}");
        self
    }
    /// Another address of this same site: `https://tienda.example`, or `https://*.citas.example` for every subdomain with one name in that place.
    /// Each address keeps sessions of its own, and a page of one cannot send changes to another. The proxy must pass the `Host` as it came.
    ///
    /// # Panics
    /// When it is not an address, or `*` would take in more than the subdomains of one domain.
    pub fn also(self, address: &str) -> Self {
        let address = address.trim_end_matches('/').to_ascii_lowercase();
        let host = address.split_once("://").map_or("", |x| x.1);
        let star = host.strip_prefix("*.");
        let good = |h: &str| !h.is_empty() && !h.contains(['*', '/', '@']);
        assert!(star.map_or(good(host), |h| good(h) && h.contains('.')), "`{address}` no es una dirección, como https://*.citas.example");
        match star.map(str::to_string) {
            None => self.also_if(move |o| o == address),
            Some(domain) => {
                let scheme = address.split_once('*').map_or("", |x| x.0).to_string();
                self.also_if(move |o| {
                    let name = o.strip_prefix(&scheme).and_then(|r| r.strip_suffix(&domain)).and_then(|r| r.strip_suffix('.'));
                    name.is_some_and(|n| !n.is_empty() && !n.contains(['.', ':', '/', '@']))
                })
            }
        }
    }
    /// Like `also`, for addresses that change while the program runs, such as the own domain of each customer: `yes` receives
    /// `https://barberia.example`. It runs with each change that a page sends, so it should look in memory.
    pub fn also_if(mut self, yes: impl Fn(&str) -> bool + Send + Sync + 'static) -> Self {
        self.also.push(Also(Arc::new(yes)));
        self
    }
    /// Whether `origin` is the public address, or another one that serves this request. `host` is where the request arrived.
    fn is_home(&self, origin: &str, host: Option<&str>) -> bool {
        if origin == self.origin {
            return true;
        }
        let scheme = |o: &str| o.split_once("://").map(|x| x.0.to_string());
        // The page and the request must be of the same address: a customer's page must not act on another customer...
        !self.also.is_empty()
            && scheme(origin) == scheme(&self.origin)
            && origin.split_once("://").is_some_and(|(_, at)| host.is_some_and(|h| h.eq_ignore_ascii_case(at)))
            && self.also.iter().any(|a| a.0(origin))
    }
    /// The public address.
    pub fn origin(&self) -> &str {
        &self.origin
    }
    /// What `role` may do. A role that nobody declared may do nothing.
    pub fn abilities(&self, role: &str) -> Vec<String> {
        self.roles.iter().find(|(r, _)| r == role).map(|(_, a)| a.clone()).unwrap_or_default()
    }
    /// The names of the roles.
    pub fn roles(&self) -> impl Iterator<Item = &str> {
        self.roles.iter().map(|(r, _)| r.as_str())
    }
}

/// An account, without its password.
#[data(row)]
#[derive(PartialEq, Eq)]
pub struct User {
    /// Its number.
    pub id: i64,
    /// In lower case.
    pub email: String,
    /// How the person wants to be called.
    pub name: String,
    /// What it may do, according to `Rules`.
    pub role: String,
    /// The person must choose a new password before anything else.
    pub temporary: bool,
}

/// Who makes a request, and what they may do in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// The person.
    pub user: User,
    /// Credential generation observed when this identity was authenticated.
    pub generation: i64,
    /// What they may do now.
    pub abilities: Vec<String>,
    /// The name of the token or of the agent that speaks for them, or empty when it is a session.
    pub token: String,
    /// The number of that token in the list of the person, or nothing when it is a session.
    pub token_id: Option<i64>,
}

impl Identity {
    /// Whether the person, and the token they use, may do `ability`.
    pub fn can(&self, ability: &str) -> bool {
        self.abilities.iter().any(|a| a == ability)
    }
    /// A 403 when `can` is false.
    pub fn authorize(&self, ability: &str) -> Result<(), Problem> {
        if self.can(ability) { Ok(()) } else { Err(Problem::new(403, "Tu cuenta no tiene permiso para esto.")) }
    }
}

/// A token as its owner sees it. The secret is shown once, when it is created.
#[data]
#[derive(PartialEq, Eq)]
#[allow(missing_docs)]
pub struct Token {
    pub id: i64,
    pub name: String,
    pub abilities: Vec<String>,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub used_at: Option<i64>,
}

/// A new token with its secret, which goes in `Authorization: Bearer`.
#[data]
#[allow(missing_docs)]
pub struct NewToken {
    pub id: i64,
    pub secret: String,
}

/// A secret of 256 random bits, in hexadecimal.
pub fn secret() -> String {
    crate::hex::encode(rand::random::<[u8; 32]>())
}

/// What the database keeps of a secret, so a leaked copy opens nothing.
pub fn fingerprint(secret: &str) -> String {
    crate::hex::encode(Sha256::digest(secret.as_bytes()))
}

/// Emails are compared in lower case and without spaces around them.
pub fn clean_email(email: &str) -> String {
    email.trim().to_lowercase()
}

/// Whether it looks like an email. Only a mail that arrives proves it.
pub fn is_email(s: &str) -> bool {
    s.len() <= 200
        && !s.contains(|c: char| c.is_whitespace() || c.is_control())
        && s.split_once('@').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && !b.contains('@'))
}

/// The name of a person, without spaces around it.
fn check_name(name: &str) -> Result<&str, Fault> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 { Err(Fault::BadName) } else { Ok(name) }
}

/// Compares two secrets in a time that says nothing about them.
pub fn same(a: &str, b: &str) -> bool {
    subtle::ConstantTimeEq::ct_eq(a.as_bytes(), b.as_bytes()).into()
}

fn words(s: &str) -> Vec<String> {
    s.split(' ').filter(|w| !w.is_empty()).map(Into::into).collect()
}

fn argon() -> Argon2<'static> {
    // RFC 9106 parameters for servers with little memory...
    Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(19_456, 2, 1, None).expect("parámetros fijos"))
}

// Each check takes 19 MiB and a whole processor, so only as many as processors run at the same time...
static TURNS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(std::thread::available_parallelism().map_or(2, |n| n.get())));

async fn slow<T: Send + 'static>(f: impl FnOnce() -> Option<T> + Send + 'static) -> Result<T, Fault> {
    let _turn = TURNS.acquire().await.map_err(|_| Fault::Unavailable)?;
    tokio::task::spawn_blocking(f).await.ok().flatten().ok_or(Fault::Unavailable)
}

async fn seal(password: &str) -> Result<String, Fault> {
    let p = password.to_string();
    slow(move || argon().hash_password(p.as_bytes()).ok().map(|h| h.to_string())).await
}

/// `None` takes as long as a real one, so that nobody learns which emails exist.
async fn matches(password: &str, sealed: Option<String>) -> Result<bool, Fault> {
    static NOBODY: LazyLock<String> = LazyLock::new(|| argon().hash_password(secret().as_bytes()).map(|h| h.to_string()).unwrap_or_default());
    let p = password.to_string();
    slow(move || {
        let real = sealed.is_some();
        let sealed = sealed.unwrap_or_else(|| NOBODY.clone());
        #[cfg(feature = "bcrypt")]
        if is_old(&sealed) {
            // Both, because an account that already changed costs both when the password is wrong...
            let ok = bcrypt::verify(&p, &sealed).unwrap_or(false);
            if !ok {
                let _ = PasswordVerifier::<str>::verify_password(&argon(), p.as_bytes(), &NOBODY);
            }
            return Some(ok);
        }
        Some(PasswordVerifier::<str>::verify_password(&argon(), p.as_bytes(), &sealed).is_ok() && real)
    })
    .await
}

/// Whether bcrypt made it, in another system.
fn is_old(sealed: &str) -> bool {
    ["$2a$", "$2b$", "$2x$", "$2y$"].iter().any(|v| sealed.starts_with(v))
}

/// What another system kept, if this one can read it.
fn readable(hash: &str) -> bool {
    if is_old(hash) {
        #[cfg(feature = "bcrypt")]
        // With more, each try would hold a processor for seconds...
        return hash.parse::<bcrypt::HashParts>().is_ok_and(|h| (4..=15).contains(&h.get_cost()));
        #[cfg(not(feature = "bcrypt"))]
        return false;
    }
    argon2::PasswordHash::new(hash).is_ok_and(|h| {
        h.algorithm.as_str().starts_with("argon2") && h.hash.is_some() && Params::try_from(&h).is_ok_and(|p| p.m_cost() <= 262_144 && p.t_cost() <= 10)
    })
}

type Notice = Arc<dyn Fn(User, String) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;
type Closed = Arc<dyn Fn(i64, Db) -> Pin<Box<dyn Future<Output = Result<(), db::Error>> + Send>> + Send + Sync>;

/// The accounts of an application. Cloning it is cheap.
#[derive(Clone)]
pub struct Accounts {
    db: Db,
    rules: Arc<Rules>,
    notice: Option<Notice>,
    closed: Closed,
    opening: Option<setup::Opening>,
}

impl Accounts {
    /// Password recovery is unavailable until `on_reset` configures delivery of its key.
    pub fn new(db: &Db, rules: Rules) -> Self {
        Self { db: db.clone(), rules: Arc::new(rules), notice: None, closed: Arc::new(|_, _| Box::pin(async { Ok(()) })), opening: None }
    }

    /// Delivers to its person the key that changes a forgotten password. It works once, for one hour.
    pub fn on_reset<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(User, String) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.notice = Some(Arc::new(move |u, k| Box::pin(f(u, k))));
        self
    }

    /// Runs when an account loses its tokens: it was turned off, or its password changed or was reset.
    /// Close here what your application keeps open for it. An explicit `set_password` with `keep` may retain one browser session.
    /// It gets the `Db` of that change.
    pub fn on_closed<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(i64, Db) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), db::Error>> + Send + 'static,
    {
        self.closed = Arc::new(move |id, db| Box::pin(f(id, db)));
        self
    }

    /// What the application decided.
    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Its database.
    pub fn db(&self) -> &Db {
        &self.db
    }

    /// The same accounts inside a transaction.
    pub fn within(&self, tx: &Db) -> Self {
        Self { db: tx.clone(), ..self.clone() }
    }

    fn check_password(&self, p: &str) -> Result<(), Fault> {
        let min = self.rules.min_password;
        if (min..=200).contains(&p.chars().count()) { Ok(()) } else { Err(Fault::WeakPassword { min }) }
    }

    /// The email as it is kept, and the password sealed.
    async fn prepare(&self, email: &str, password: &str) -> Result<(String, String), Fault> {
        let email = clean_email(email);
        if !is_email(&email) {
            return Err(Fault::BadEmail);
        }
        self.check_password(password)?;
        Ok((email, seal(password).await?))
    }

    /// Creates an account. With `temporary`, the person must choose another password first. Any account closes `/setup`.
    pub async fn create(&self, email: &str, name: &str, role: &str, password: &str, temporary: bool) -> Result<User, Fault> {
        let (email, sealed) = self.prepare(email, password).await?;
        let work = |tx: Db| async move {
            setup::mark(&tx).await?;
            self.within(&tx).insert(&email, name, role, &sealed, temporary).await
        };
        if self.db.in_tx() { work(self.db.clone()).await } else { self.db.tx(work).await }
    }

    /// Creates an account with the password that another system kept, so that its person enters with the same one.
    ///
    /// It reads Argon2, and bcrypt with the `bcrypt` feature. A bcrypt one is kept as Argon2 the first time that the person enters.
    pub async fn import(&self, email: &str, name: &str, role: &str, hash: &str) -> Result<User, Fault> {
        let email = clean_email(email);
        if !is_email(&email) {
            return Err(Fault::BadEmail);
        }
        if !readable(hash) {
            return Err(Fault::BadHash);
        }
        let work = |tx: Db| async move {
            setup::mark(&tx).await?;
            self.within(&tx).insert(&email, name, role, hash, false).await
        };
        if self.db.in_tx() { work(self.db.clone()).await } else { self.db.tx(work).await }
    }

    /// Makes a wrong password cost the same in every account while some still have bcrypt: otherwise the time would tell which emails exist.
    #[cfg(feature = "bcrypt")]
    async fn even(&self, password: &str) -> Result<(), Fault> {
        let cost: Option<String> = sql!("SELECT max(substr(password, 5, 2)) FROM auth_users WHERE password LIKE '$2%'").scalar(&self.db).await?;
        let Some(cost) = cost.and_then(|c| c.parse().ok()) else { return Ok(()) };
        let p = password.to_string();
        slow(move || bcrypt::hash_with_salt(p, cost, [7; 16]).ok().map(|_| ())).await
    }

    /// Keeps as Argon2 a password that came as bcrypt. If somebody changed it in the meantime, theirs stays.
    #[cfg(feature = "bcrypt")]
    async fn renew(&self, id: i64, old: &str, password: &str) -> Result<(), Fault> {
        let new = seal(password).await?;
        sql!("UPDATE auth_users SET password = {new} WHERE id = {id} AND password = {old}").exec(&self.db).await?;
        Ok(())
    }

    /// Like `import`, with the number that the account already had, when other tables point to it. The next accounts go after the highest one.
    /// In PostgreSQL it needs the owner of the tables, like the migrations.
    pub async fn import_as(&self, id: i64, email: &str, name: &str, role: &str, hash: &str) -> Result<User, Fault> {
        let work = |tx: Db| async move {
            let new = self.within(&tx).import(email, name, role, hash).await?;
            match sql!("UPDATE auth_users SET id = {id} WHERE id = {new.id}").exec(&tx).await {
                Ok(_) => {}
                Err(db::Error::Unique(_)) => return Err(Fault::NumberTaken),
                Err(e) => return Err(e.into()),
            }
            if tx.dialect() == Dialect::Postgres {
                sql!("SELECT setval(pg_get_serial_sequence('auth_users', 'id'), (SELECT max(id) FROM auth_users))").exec(&tx).await?;
            }
            Ok(User { id, ..new })
        };
        if self.db.in_tx() { work(self.db.clone()).await } else { self.db.tx(work).await }
    }

    /// The active account with that email.
    pub async fn find(&self, email: &str) -> Result<Option<User>, Fault> {
        Ok(sql!("SELECT id, email, name, role, temporary FROM auth_users WHERE email = {clean_email(email)} AND active").opt(&self.db).await?)
    }

    async fn insert(&self, email: &str, name: &str, role: &str, sealed: &str, temporary: bool) -> Result<User, Fault> {
        let t = self.db.now();
        sql!(
            "INSERT INTO auth_users (email, name, role, password, temporary, created_at) VALUES ({email}, {name.trim()}, {role}, {sealed}, {temporary}, {t})
             RETURNING id, email, name, role, temporary"
        )
        .one(&self.db)
        .await
        .map_err(|e| if matches!(e, db::Error::Unique(_)) { Fault::EmailTaken } else { e.into() })
    }

    /// Checks a password and opens a session. The answer is the secret that the cookie carries.
    /// Five failures in 15 minutes stop the account, and an unknown email takes as long as a known one.
    pub async fn sign_in(&self, email: &str, password: &str) -> Result<String, Fault> {
        let (id, generation) = self.verify(email, password).await?;
        self.open_session_at(id, generation).await
    }

    async fn verify(&self, email: &str, password: &str) -> Result<(i64, i64), Fault> {
        let (db, email, t) = (&self.db, clean_email(email), self.db.now());
        if email.len() > 200 || password.len() > 1000 {
            return Err(Fault::WrongPassword);
        }
        sql!("DELETE FROM auth_tries WHERE at < {t - WINDOW}").exec(db).await?;
        // Counted before the slow check, so parallel guesses do not slip through...
        sql!("INSERT INTO auth_tries (email, at) VALUES ({email}, {t})").exec(db).await?;
        if sql!("SELECT count(*) FROM auth_tries WHERE email = {email}").scalar::<i64>(db).await? > MAX_TRIES {
            return Err(Fault::TooManyTries);
        }
        let found: Option<(i64, String, i64)> = sql!("SELECT id, password, generation FROM auth_users WHERE email = {email} AND active").opt(db).await?;
        let (id, sealed, generation) = found.map_or((None, None, None), |(id, sealed, generation)| (Some(id), Some(sealed), Some(generation)));
        #[cfg(feature = "bcrypt")]
        let old = sealed.clone().filter(|s| is_old(s));
        let ok = matches(password, sealed).await?;
        #[cfg(feature = "bcrypt")]
        if !ok && old.is_none() {
            self.even(password).await?;
        }
        let (true, Some(id), Some(generation)) = (ok, id, generation) else { return Err(Fault::WrongPassword) };
        #[cfg(feature = "bcrypt")]
        if let Some(old) = old {
            self.renew(id, &old, password).await?;
        }
        sql!("DELETE FROM auth_tries WHERE email = {email}").exec(db).await?;
        Ok((id, generation))
    }

    /// Opens a session without a password, for sign-up or another way to prove who it is.
    pub async fn open_session(&self, user: i64) -> Result<String, Fault> {
        let generation: Option<i64> = sql!("SELECT generation FROM auth_users WHERE id = {user} AND active").scalar_opt(&self.db).await?;
        self.open_session_at(user, generation.ok_or(Fault::NotFound)?).await
    }

    async fn open_session_at(&self, user: i64, generation: i64) -> Result<String, Fault> {
        let (key, t) = (secret(), self.db.now());
        let until = t + self.rules.session_days * DAY;
        sql!("DELETE FROM auth_sessions WHERE expires_at < {t}").exec(&self.db).await?;
        if sql!(
            "INSERT INTO auth_sessions (hash, user_id, expires_at, confirmed_at, generation)
             SELECT {fingerprint(&key)}, id, {until}, {t}, {generation} FROM auth_users WHERE id = {user} AND generation = {generation} AND active"
        )
        .exec(&self.db)
        .await?
            == 0
        {
            return Err(Fault::WrongPassword);
        }
        Ok(key)
    }

    /// Whether the person of the session `key` proved who they are in the last `seconds`. Signing in counts.
    /// Ask before what a stolen session must not do, and call `confirm` when it is false.
    pub async fn recent(&self, key: &str, seconds: i64) -> Result<bool, Fault> {
        Ok(self.recent_generation(key, seconds).await?.is_some())
    }

    pub(crate) async fn recent_generation(&self, key: &str, seconds: i64) -> Result<Option<i64>, Fault> {
        let t = self.db.now();
        let since = t - seconds;
        Ok(sql!(
            "SELECT s.generation FROM auth_sessions s JOIN auth_users u ON u.id = s.user_id
             WHERE s.hash = {fingerprint(key)} AND s.confirmed_at > {since} AND s.expires_at > {t}
             AND s.generation = u.generation AND u.active"
        )
        .scalar_opt(&self.db)
        .await?)
    }

    #[cfg(feature = "mcp")]
    pub(crate) async fn session_generation(&self, key: &str) -> Result<Option<i64>, Fault> {
        let t = self.db.now();
        Ok(sql!(
            "SELECT s.generation FROM auth_sessions s JOIN auth_users u ON u.id = s.user_id
             WHERE s.hash = {fingerprint(key)} AND s.expires_at > {t} AND s.generation = u.generation AND u.active"
        )
        .scalar_opt(&self.db)
        .await?)
    }

    /// Checks the password of `who` again and renews `recent` for the session `key`. Failures count like the ones of `sign_in`.
    pub async fn confirm(&self, who: &User, password: &str, key: &str) -> Result<(), Fault> {
        self.confirm_generation(who, password, key).await.map(drop)
    }

    pub(crate) async fn confirm_generation(&self, who: &User, password: &str, key: &str) -> Result<i64, Fault> {
        let ((id, generation), t) = (self.verify(&who.email, password).await?, self.db.now());
        if id != who.id
            || sql!(
                "UPDATE auth_sessions SET confirmed_at = {t} WHERE hash = {fingerprint(key)} AND user_id = {id} AND generation = {generation}
                 AND EXISTS (SELECT 1 FROM auth_users WHERE id = {id} AND generation = {generation} AND active)"
            )
            .exec(&self.db)
            .await?
                == 0
        {
            return Err(Fault::WrongPassword);
        }
        Ok(generation)
    }

    /// Closes the session of `key`.
    pub async fn sign_out(&self, key: &str) -> Result<(), Fault> {
        sql!("DELETE FROM auth_sessions WHERE hash = {fingerprint(key)}").exec(&self.db).await?;
        Ok(())
    }

    /// The person of a session, if it is still open.
    pub async fn session(&self, key: &str) -> Result<Option<Identity>, Fault> {
        #[derive(Row)]
        struct Line {
            id: i64,
            email: String,
            name: String,
            role: String,
            temporary: bool,
            generation: i64,
        }
        let t = self.db.now();
        let line: Option<Line> = sql!(
            "SELECT u.id, u.email, u.name, u.role, u.temporary, u.generation FROM auth_sessions s JOIN auth_users u ON u.id = s.user_id
             WHERE s.hash = {fingerprint(key)} AND s.expires_at > {t} AND s.generation = u.generation AND u.active"
        )
        .opt(&self.db)
        .await?;
        Ok(line.map(|line| {
            let user = User { id: line.id, email: line.email, name: line.name, role: line.role, temporary: line.temporary };
            Identity { abilities: self.rules.abilities(&user.role), user, generation: line.generation, token: String::new(), token_id: None }
        }))
    }

    /// The account with this number.
    pub async fn user(&self, id: i64) -> Result<Option<User>, Fault> {
        Ok(sql!("SELECT id, email, name, role, temporary FROM auth_users WHERE id = {id}").opt(&self.db).await?)
    }

    /// Every account, by name, and whether it is active.
    pub async fn users(&self) -> Result<Vec<(User, bool)>, Fault> {
        #[derive(Row)]
        struct Line {
            id: i64,
            email: String,
            name: String,
            role: String,
            temporary: bool,
            active: bool,
        }
        let all: Vec<Line> = sql!("SELECT id, email, name, role, temporary, active FROM auth_users ORDER BY name, id").all(&self.db).await?;
        Ok(all.into_iter().map(|l| (User { id: l.id, email: l.email, name: l.name, role: l.role, temporary: l.temporary }, l.active)).collect())
    }

    /// Changes the role of an account, or turns it off and closes its sessions and tokens.
    /// With `keep`, the last active account of that role cannot lose it: `Fault::LastOne`.
    pub async fn update(&self, id: i64, role: &str, active: bool, keep: Option<&str>) -> Result<(), Fault> {
        let me = self.clone();
        self.db
            .tx(|tx| async move {
                if let Some(keep) = keep.filter(|k| *k != role || !active) {
                    // Two people who remove each other at the same time take turns here. SQLite already does...
                    let holders: Vec<i64> = sql!("SELECT id FROM auth_users WHERE role = {keep} AND active ORDER BY id")
                        .and_if(tx.dialect() == Dialect::Postgres, || sql!("FOR UPDATE"))
                        .scalars(&tx)
                        .await?;
                    if holders == [id] {
                        return Err(Fault::LastOne { role: keep.into() });
                    }
                }
                let changed = if active {
                    sql!("UPDATE auth_users SET role = {role}, active = TRUE WHERE id = {id}").exec(&tx).await?
                } else {
                    sql!("UPDATE auth_users SET role = {role}, active = FALSE, generation = generation + 1 WHERE id = {id}").exec(&tx).await?
                };
                if changed == 0 {
                    return Err(Fault::NotFound);
                }
                if active { Ok(()) } else { me.within(&tx).close_all(id, None).await }
            })
            .await
    }

    /// Closes the sessions of an account, except the one of `keep`, and revokes all its tokens.
    async fn close_all(&self, id: i64, keep: Option<&str>) -> Result<(), Fault> {
        let hash = keep.map(fingerprint).unwrap_or_default();
        sql!("DELETE FROM auth_sessions WHERE user_id = {id} AND hash <> {hash}").exec(&self.db).await?;
        if keep.is_some() {
            sql!(
                "UPDATE auth_sessions SET generation = (SELECT generation FROM auth_users WHERE id = {id}), confirmed_at = 0
                 WHERE user_id = {id} AND hash = {hash}"
            )
            .exec(&self.db)
            .await?;
        }
        sql!("DELETE FROM auth_resets WHERE user_id = {id}").exec(&self.db).await?;
        sql!("DELETE FROM auth_tokens WHERE user_id = {id}").exec(&self.db).await?;
        (self.closed)(id, self.db.clone()).await?;
        Ok(())
    }

    /// Sets a password and closes every session but the one of `keep`. Only use `keep` when retaining that cookie is safe.
    pub async fn set_password(&self, id: i64, password: &str, temporary: bool, keep: Option<&str>) -> Result<(), Fault> {
        self.set_password_if_generation(id, password, temporary, keep, None).await
    }

    async fn set_password_if_generation(&self, id: i64, password: &str, temporary: bool, keep: Option<&str>, expected: Option<i64>) -> Result<(), Fault> {
        self.check_password(password)?;
        let (sealed, me) = (seal(password).await?, self.clone());
        self.db
            .tx(|tx| async move {
                let changed = if let Some(generation) = expected {
                    sql!(
                        "UPDATE auth_users SET password = {sealed}, temporary = {temporary}, invited_at = NULL, generation = generation + 1
                         WHERE id = {id} AND generation = {generation}"
                    )
                    .exec(&tx)
                    .await?
                } else {
                    sql!("UPDATE auth_users SET password = {sealed}, temporary = {temporary}, invited_at = NULL, generation = generation + 1 WHERE id = {id}")
                        .exec(&tx)
                        .await?
                };
                if changed == 0 {
                    return Err(if expected.is_some() { Fault::WrongPassword } else { Fault::NotFound });
                }
                me.within(&tx).close_all(id, keep).await
            })
            .await
    }

    /// Changes the password of a person who knows the current one and closes every session, also the one that asks.
    pub async fn change_password(&self, who: &User, current: &str, new: &str) -> Result<(), Fault> {
        let (id, generation) = self.verify(&who.email, current).await?;
        if id != who.id {
            return Err(Fault::WrongPassword);
        }
        self.set_password_if_generation(id, new, false, None, Some(generation)).await
    }

    /// Sends a key to change a forgotten password. It answers the same when the account does not exist.
    pub async fn forgot_password(&self, email: &str) -> Result<(), Fault> {
        #[derive(Row)]
        struct Line {
            id: i64,
            email: String,
            name: String,
            role: String,
            temporary: bool,
            generation: i64,
        }
        // Without delivery, refuse every address before looking up an account or making a usable key.
        let Some(notice) = &self.notice else { return Err(Fault::NoDelivery) };
        let (db, key, t) = (&self.db, secret(), self.db.now());
        sql!("DELETE FROM auth_resets WHERE expires_at < {t}").exec(db).await?;
        let found: Option<Line> =
            sql!("SELECT id, email, name, role, temporary, generation FROM auth_users WHERE email = {clean_email(email)} AND active").opt(db).await?;
        let Some(line) = found else { return Ok(()) };
        let (u, generation) = (User { id: line.id, email: line.email, name: line.name, role: line.role, temporary: line.temporary }, line.generation);
        // Three waiting keys are enough, or anyone could fill a mailbox...
        if sql!("SELECT count(*) FROM auth_resets WHERE user_id = {u.id} AND generation = {generation}").scalar::<i64>(db).await? >= 3 {
            return Ok(());
        }
        if sql!(
            "INSERT INTO auth_resets (hash, user_id, expires_at, generation)
             SELECT {fingerprint(&key)}, id, {t + 3600}, {generation}
             FROM auth_users WHERE id = {u.id} AND generation = {generation} AND active"
        )
        .exec(db)
        .await?
            > 0
        {
            notice(u, key).await;
        }
        Ok(())
    }

    /// Creates an account without a password and returns the key with which its person chooses one, for an invitation that lasts `seconds`.
    /// Send them `Screens::reset_link(&key)`. The account exists from now on, and nobody can enter it before that.
    /// Inside a transaction, both stay or neither.
    pub async fn invite(&self, email: &str, name: &str, role: &str, seconds: i64) -> Result<(User, String), Fault> {
        let u = self.create(email, name, role, &secret(), false).await?;
        sql!("UPDATE auth_users SET invited_at = {self.db.now()} WHERE id = {u.id}").exec(&self.db).await?;
        let key = self.password_key(u.id, seconds).await?;
        Ok((u, key))
    }

    /// The active accounts that were invited and whose person has not chosen a password, the oldest first.
    pub async fn invited(&self) -> Result<Vec<Invited>, Fault> {
        #[derive(Row)]
        struct Line {
            id: i64,
            email: String,
            name: String,
            role: String,
            temporary: bool,
            invited_at: i64,
            until: Option<i64>,
        }
        let t = self.db.now();
        let all: Vec<Line> = sql!(
            "SELECT id, email, name, role, temporary, invited_at,
                    (SELECT max(expires_at) FROM auth_resets r WHERE r.user_id = u.id AND r.generation = u.generation AND r.expires_at > {t}) AS until
             FROM auth_users u WHERE invited_at IS NOT NULL AND active ORDER BY invited_at, id"
        )
        .all(&self.db)
        .await?;
        Ok(all
            .into_iter()
            .map(|l| Invited { user: User { id: l.id, email: l.email, name: l.name, role: l.role, temporary: l.temporary }, at: l.invited_at, until: l.until })
            .collect())
    }

    /// Whose key it is, and whether they were invited and choose their first password. Nothing when the key does not work.
    pub(crate) async fn key_owner(&self, key: &str) -> Result<Option<(User, bool)>, Fault> {
        let (hash, t) = (fingerprint(key), self.db.now());
        let found: Option<(i64, bool)> = sql!(
            "SELECT u.id, u.invited_at IS NOT NULL FROM auth_resets r JOIN auth_users u ON u.id = r.user_id AND u.generation = r.generation
             WHERE r.hash = {hash} AND r.expires_at > {t} AND u.active"
        )
        .opt(&self.db)
        .await?;
        let Some((id, invited)) = found else { return Ok(None) };
        Ok(self.user(id).await?.map(|u| (u, invited)))
    }

    /// A key to choose a password that lasts `seconds`: to invite somebody again, or for a person that you attend yourself.
    /// It gives the account to whoever has it, so ask for permission before. The keys that this person already had stop working.
    pub async fn password_key(&self, user: i64, seconds: i64) -> Result<String, Fault> {
        let (key, until) = (secret(), self.db.now() + seconds);
        sql!("DELETE FROM auth_resets WHERE user_id = {user}").exec(&self.db).await?;
        let made = sql!(
            "INSERT INTO auth_resets (hash, user_id, expires_at, generation)
             SELECT {fingerprint(&key)}, id, {until}, generation FROM auth_users WHERE id = {user} AND active"
        )
        .exec(&self.db)
        .await?;
        if made == 0 { Err(Fault::NotFound) } else { Ok(key) }
    }

    /// Uses a key once to set a new password. It closes every session and token of the account.
    pub async fn reset_password(&self, key: &str, password: &str) -> Result<(), Fault> {
        self.check_password(password)?;
        let (t, hash, me) = (self.db.now(), fingerprint(key), self.clone());
        self.db
            .tx(|tx| async move {
                let found: Option<(i64, i64)> = sql!("SELECT user_id, generation FROM auth_resets WHERE hash = {hash} AND expires_at > {t}").opt(&tx).await?;
                let (id, generation) = found.ok_or(Fault::BadKey)?;
                if tx.dialect() == Dialect::Postgres {
                    let locked: Option<i64> = sql!("SELECT id FROM auth_users WHERE id = {id} FOR UPDATE").scalar_opt(&tx).await?;
                    if locked.is_none() {
                        return Err(Fault::BadKey);
                    }
                }
                let consumed: Option<i64> = sql!(
                    "DELETE FROM auth_resets WHERE hash = {hash} AND expires_at > {t} AND generation = {generation}
                     AND EXISTS (SELECT 1 FROM auth_users WHERE id = {id} AND generation = {generation} AND active) RETURNING user_id"
                )
                .scalar_opt(&tx)
                .await?;
                if consumed != Some(id) {
                    return Err(Fault::BadKey);
                }
                me.within(&tx).set_password(id, password, false, None).await
            })
            .await
    }

    /// Creates a token for `who`. Callers must prove the person's identity; an identity from before credential revocation cannot issue one.
    /// Without `days` it never expires.
    pub async fn create_token(&self, who: &Identity, name: &str, abilities: &[String], days: Option<i64>) -> Result<NewToken, Fault> {
        self.create_token_at_generation(who, name, abilities, days, who.generation).await
    }

    pub(crate) async fn create_token_at_generation(
        &self,
        who: &Identity,
        name: &str,
        abilities: &[String],
        days: Option<i64>,
        generation: i64,
    ) -> Result<NewToken, Fault> {
        if who.generation != generation {
            return Err(Fault::WrongPassword);
        }
        let mine: Vec<&str> = abilities.iter().filter(|a| who.can(a) && !a.contains(' ')).map(String::as_str).collect();
        let (key, t) = (format!("st_{}", secret()), self.db.now());
        let until = days.map(|d| t + d * DAY);
        let id: Option<i64> = sql!(
            "INSERT INTO auth_tokens (hash, user_id, name, abilities, created_at, expires_at, generation)
             SELECT {fingerprint(&key)}, id, {name}, {mine.join(\" \")}, {t}, {until}, {generation}
             FROM auth_users WHERE id = {who.user.id} AND generation = {generation} AND active RETURNING id"
        )
        .scalar_opt(&self.db)
        .await?;
        let id = id.ok_or(Fault::WrongPassword)?;
        Ok(NewToken { id, secret: key })
    }

    /// The tokens of a person, newest first.
    pub async fn tokens(&self, user: i64) -> Result<Vec<Token>, Fault> {
        #[derive(Row)]
        struct Line {
            id: i64,
            name: String,
            abilities: String,
            created_at: i64,
            expires_at: Option<i64>,
            used_at: Option<i64>,
        }
        let all: Vec<Line> = sql!(
            "SELECT k.id, k.name, k.abilities, k.created_at, k.expires_at, k.used_at FROM auth_tokens k
             JOIN auth_users u ON u.id = k.user_id AND u.generation = k.generation WHERE k.user_id = {user} ORDER BY k.id DESC"
        )
        .all(&self.db)
        .await?;
        Ok(all
            .into_iter()
            .map(|l| Token { id: l.id, name: l.name, abilities: words(&l.abilities), created_at: l.created_at, expires_at: l.expires_at, used_at: l.used_at })
            .collect())
    }

    /// Deletes a token of this person.
    pub async fn delete_token(&self, user: i64, id: i64) -> Result<(), Fault> {
        if sql!("DELETE FROM auth_tokens WHERE id = {id} AND user_id = {user}").exec(&self.db).await? == 0 { Err(Fault::NotFound) } else { Ok(()) }
    }

    /// Who a token speaks for. Losing an ability in the role takes it from the token too.
    pub async fn token(&self, secret: &str) -> Result<Option<Identity>, Fault> {
        self.token_where(sql!("k.hash = {fingerprint(secret)}")).await
    }

    /// Who a token speaks for, by the number of `Identity::token_id`. For work that a token left waiting and that
    /// must not outlive it: nothing when the person deleted the token.
    pub async fn token_by_id(&self, id: i64) -> Result<Option<Identity>, Fault> {
        self.token_where(sql!("k.id = {id}")).await
    }

    async fn token_where(&self, which: db::Query) -> Result<Option<Identity>, Fault> {
        #[derive(Row)]
        struct Line {
            id: i64,
            email: String,
            name: String,
            role: String,
            temporary: bool,
            token_id: i64,
            token: String,
            abilities: String,
            used_at: Option<i64>,
            generation: i64,
        }
        let t = self.db.now();
        let found: Option<Line> = sql!(
            "SELECT u.id, u.email, u.name, u.role, u.temporary, k.id AS token_id, k.name AS token, k.abilities, k.used_at, k.generation
             FROM auth_tokens k JOIN auth_users u ON u.id = k.user_id AND u.generation = k.generation
             WHERE (k.expires_at IS NULL OR k.expires_at > {t}) AND u.active AND"
        )
        .and(which)
        .opt(&self.db)
        .await?;
        let Some(l) = found else { return Ok(None) };
        // Once a minute is enough to know if a token is alive...
        if l.used_at.unwrap_or(0) < t - 60 {
            sql!("UPDATE auth_tokens SET used_at = {t} WHERE id = {l.token_id}").exec(&self.db).await?;
        }
        Ok(Some(self.speaking(
            User { id: l.id, email: l.email, name: l.name, role: l.role, temporary: l.temporary },
            &l.abilities,
            l.token,
            l.token_id,
            l.generation,
        )))
    }

    /// A person through a token or an agent, with what both of them may do.
    pub(crate) fn speaking(&self, user: User, abilities: &str, token: String, token_id: i64, generation: i64) -> Identity {
        let role = self.rules.abilities(&user.role);
        Identity { abilities: words(abilities).into_iter().filter(|a| role.contains(a)).collect(), user, generation, token, token_id: Some(token_id) }
    }
}

#[cfg(test)]
mod generation_tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::db::migrate;
    use crate::testing::databases;

    fn rules() -> Rules {
        Rules::new("https://example.test").role("member", &["read"])
    }

    #[tokio::test]
    async fn a_late_session_or_token_cannot_survive_a_password_change_or_reactivation() {
        for db in databases("auth_late_credentials").await {
            migrate(&db, &[migrations()]).await.unwrap();
            let accounts = Accounts::new(&db, rules());
            let user = accounts.create("ana@example.test", "Ana", "member", "original password", false).await.unwrap();
            let (id, old_generation) = accounts.verify(&user.email, "original password").await.unwrap();
            let cookie = accounts.sign_in(&user.email, "original password").await.unwrap();
            let who = accounts.session(&cookie).await.unwrap().unwrap();
            accounts.change_password(&who.user, "original password", "changed password").await.unwrap();

            assert!(matches!(accounts.open_session_at(id, old_generation).await, Err(Fault::WrongPassword)));
            assert!(matches!(accounts.create_token(&who, "late", &["read".into()], None).await, Err(Fault::WrongPassword)));
            assert!(accounts.session(&cookie).await.unwrap().is_none());
            let late_cookie = secret();
            let late_token = format!("st_{}", secret());
            let late_reset = secret();
            let t = db.now();
            sql!(
                "INSERT INTO auth_sessions (hash, user_id, expires_at, confirmed_at, generation)
                 VALUES ({fingerprint(&late_cookie)}, {id}, {t + 3600}, {t}, {old_generation})"
            )
            .exec(&db)
            .await
            .unwrap();
            sql!(
                "INSERT INTO auth_tokens (hash, user_id, name, abilities, created_at, generation)
                 VALUES ({fingerprint(&late_token)}, {id}, 'late', 'read', {t}, {old_generation})"
            )
            .exec(&db)
            .await
            .unwrap();
            sql!(
                "INSERT INTO auth_resets (hash, user_id, expires_at, generation)
                 VALUES ({fingerprint(&late_reset)}, {id}, {t + 3600}, {old_generation})"
            )
            .exec(&db)
            .await
            .unwrap();
            assert!(accounts.session(&late_cookie).await.unwrap().is_none());
            assert!(accounts.token(&late_token).await.unwrap().is_none());
            assert!(matches!(accounts.reset_password(&late_reset, "unexpected password").await, Err(Fault::BadKey)));

            let (_, generation_before_deactivation) = accounts.verify(&user.email, "changed password").await.unwrap();
            accounts.update(id, "member", false, None).await.unwrap();
            accounts.update(id, "member", true, None).await.unwrap();
            let stale_after_reactivation = format!("st_{}", secret());
            sql!(
                "INSERT INTO auth_tokens (hash, user_id, name, abilities, created_at, generation)
                 VALUES ({fingerprint(&stale_after_reactivation)}, {id}, 'late', 'read', {t}, {generation_before_deactivation})"
            )
            .exec(&db)
            .await
            .unwrap();
            assert!(accounts.token(&stale_after_reactivation).await.unwrap().is_none());
        }
    }

    #[tokio::test]
    async fn two_changes_verified_under_one_generation_cannot_both_commit() {
        for db in databases("auth_password_cas").await {
            migrate(&db, &[migrations()]).await.unwrap();
            let accounts = Accounts::new(&db, rules());
            let user = accounts.create("ana@example.test", "Ana", "member", "original password", false).await.unwrap();
            let (_, generation) = accounts.verify(&user.email, "original password").await.unwrap();
            let (a, b) = tokio::join!(
                accounts.set_password_if_generation(user.id, "first new password", false, None, Some(generation)),
                accounts.set_password_if_generation(user.id, "other new password", false, None, Some(generation)),
            );
            assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
            assert!(matches!((&a, &b), (Ok(()), Err(Fault::WrongPassword)) | (Err(Fault::WrongPassword), Ok(()))));
            let winner = if a.is_ok() { "first new password" } else { "other new password" };
            let loser = if a.is_ok() { "other new password" } else { "first new password" };
            assert!(accounts.sign_in(&user.email, winner).await.is_ok());
            assert!(matches!(accounts.sign_in(&user.email, loser).await, Err(Fault::WrongPassword)));
        }
    }

    #[tokio::test]
    async fn two_reset_links_cannot_overwrite_each_other() {
        for db in databases("auth_reset_race").await {
            migrate(&db, &[migrations()]).await.unwrap();
            let keys = Arc::new(Mutex::new(Vec::<String>::new()));
            let collected = keys.clone();
            let accounts = Accounts::new(&db, rules()).on_reset(move |_, key| {
                collected.lock().unwrap().push(key);
                async {}
            });
            let user = accounts.create("ana@example.test", "Ana", "member", "original password", false).await.unwrap();
            accounts.forgot_password(&user.email).await.unwrap();
            accounts.forgot_password(&user.email).await.unwrap();
            let keys = keys.lock().unwrap().clone();
            let (a, b) = tokio::join!(accounts.reset_password(&keys[0], "first new password"), accounts.reset_password(&keys[1], "other new password"),);
            assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
            assert!(matches!((&a, &b), (Ok(()), Err(Fault::BadKey)) | (Err(Fault::BadKey), Ok(()))));
            let winner = if a.is_ok() { "first new password" } else { "other new password" };
            assert!(accounts.sign_in(&user.email, winner).await.is_ok());
        }
    }
}
