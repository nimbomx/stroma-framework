//! The ChatGPT plan of the person who develops, on their own computer and only for them.
//!
//! This lives in its own Cargo feature, `chatgpt`, so that a published program does not even carry it. The rules are checked before every
//! request, not only at the start: see [`check_local`]. The steps come from <https://developers.openai.com/siwc/token-sharing-open-source>.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{IsTerminal, Read, Write};
use std::net::IpAddr;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;

use crate::ai::wire::{self, list, text};
use crate::ai::{Answer, Ear, Fault, OpenAi, Provider, Reason, Request};

/// How long a permission lasts: a day of work. A forgotten program stops by itself.
pub const HOURS: i64 = 12;

const ISSUER: &str = "https://auth.openai.com";
const RESOURCE: &str = "https://api.openai.com/v1";
const USE_PLAN: &str = "chatgpt.tokens.use.direct";
const SCOPES: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";

/// What continuous integration, containers, hosting companies and remote sessions leave in the environment.
const ELSEWHERE: [&str; 18] = [
    "CI",
    "KUBERNETES_SERVICE_HOST",
    "container",
    "SSH_CONNECTION",
    "SSH_CLIENT",
    "SSH_TTY",
    "DYNO",
    "FLY_APP_NAME",
    "RENDER",
    "RAILWAY_ENVIRONMENT",
    "RAILWAY_ENVIRONMENT_NAME",
    "VERCEL",
    "NETLIFY",
    "K_SERVICE",
    "AWS_EXECUTION_ENV",
    "ECS_CONTAINER_METADATA_URI_V4",
    "WEBSITE_INSTANCE_ID",
    "CODESPACES",
];

/// Why something did not happen, as a sentence for the person.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Stopped(pub String);

fn stop<T>(why: impl Into<String>) -> Result<T, Stopped> {
    Err(Stopped(why.into()))
}

/// Checks that this is the person's own computer and that nobody else can reach this program.
pub fn check_local() -> Result<(), Stopped> {
    not_elsewhere(|n| std::env::var(n).ok())?;
    for p in ["/.dockerenv", "/run/.containerenv"] {
        if Path::new(p).exists() {
            return stop("La suscripción de ChatGPT no sirve dentro de un contenedor. Usa una llave de la API.");
        }
    }
    not_open_to_others()
}

fn not_elsewhere(var: impl Fn(&str) -> Option<String>) -> Result<(), Stopped> {
    match ELSEWHERE.iter().find(|n| var(n).is_some_and(|v| !v.is_empty())) {
        Some(n) => stop(format!(
            "La suscripción de ChatGPT solo sirve en tu propia máquina, y `{n}` dice que este programa corre en otro lugar. Usa una llave de la API."
        )),
        None => Ok(()),
    }
}

/// It asks the system for the ports of this process, so it does not matter which function opened them. If the system does not answer, it refuses.
fn not_open_to_others() -> Result<(), Stopped> {
    match doors() {
        Ok(all) if all.iter().all(|a| a.is_some_and(|a| a.to_canonical().is_loopback())) => Ok(()),
        Ok(_) => stop("Este programa atiende a otras máquinas, y la suscripción de ChatGPT es solo para ti. Escucha en 127.0.0.1, o usa una llave de la API."),
        Err(e) => stop(format!("No pude saber si este programa atiende a otras máquinas ({e}), así que no uso tu suscripción.")),
    }
}

/// The addresses where this process listens. `None` is any address, or one that cannot be read.
#[cfg(target_os = "linux")]
fn doors() -> std::io::Result<Vec<Option<IpAddr>>> {
    let mut mine = std::collections::HashSet::new();
    for fd in fs::read_dir("/proc/self/fd")? {
        // One may be closed while this looks...
        let Ok(to) = fs::read_link(fd?.path()) else { continue };
        if let Some(n) = to.to_str().and_then(|t| t.strip_prefix("socket:[")?.strip_suffix(']')) {
            mine.insert(n.to_string());
        }
    }
    let mut out = vec![];
    for (file, long) in [("/proc/self/net/tcp", 8), ("/proc/self/net/tcp6", 32)] {
        let table = match fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) if long == 32 && e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        for line in table.lines().skip(1) {
            let f: Vec<&str> = line.split_whitespace().collect();
            // 0A is LISTEN, and the tenth column is the number of the socket...
            if f.get(3) == Some(&"0A") && f.get(9).is_some_and(|n| mine.contains(*n)) {
                out.push(f[1].split(':').next().filter(|a| a.len() == long).and_then(from_proc));
            }
        }
    }
    Ok(out)
}

/// The kernel writes each group of 4 bytes as a number of this machine.
#[cfg(target_os = "linux")]
fn from_proc(hex: &str) -> Option<IpAddr> {
    use std::net::{Ipv4Addr, Ipv6Addr};
    let mut b = vec![];
    for i in (0..hex.len()).step_by(8) {
        b.extend(u32::from_str_radix(hex.get(i..i + 8)?, 16).ok()?.to_ne_bytes());
    }
    match b.len() {
        4 => Some(Ipv4Addr::from(<[u8; 4]>::try_from(b).ok()?).into()),
        16 => Some(Ipv6Addr::from(<[u8; 16]>::try_from(b).ok()?).into()),
        _ => None,
    }
}

/// macOS always has `lsof`. With no ports it ends with 1 and writes nothing.
#[cfg(not(target_os = "linux"))]
fn doors() -> std::io::Result<Vec<Option<IpAddr>>> {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("/usr/sbin/lsof").args(["-a", "-w", "-nP", "-iTCP", "-sTCP:LISTEN", "-Fn", "-p", &pid]).output()?;
    if !out.stderr.is_empty() {
        return Err(std::io::Error::other("lsof no contestó"));
    }
    Ok(from_lsof(&String::from_utf8_lossy(&out.stdout)))
}

/// Lines such as `n127.0.0.1:8080`, `n[::1]:8080` and `n*:8080`.
#[cfg(any(test, not(target_os = "linux")))]
fn from_lsof(t: &str) -> Vec<Option<IpAddr>> {
    let one = |l: &str| l.rsplit_once(':')?.0.trim_matches(['[', ']']).parse().ok();
    t.lines().filter_map(|l| l.strip_prefix('n')).map(one).collect()
}

/// What is saved. It never holds the name nor the mail of the person.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Account {
    client_id: String,
    subject: String,
    access: String,
    refresh: String,
    /// When the access ends, and when the permission of the person ends, in seconds.
    expires: i64,
    until: i64,
}

impl Account {
    /// The same program and person, without access.
    fn closed(&self) -> Self {
        Self { client_id: self.client_id.clone(), subject: self.subject.clone(), ..Self::default() }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Tokens {
    access_token: String,
    refresh_token: String,
    id_token: String,
    expires_in: i64,
    scope: String,
}

/// Where everything is. The tests change it, and nobody else can.
#[derive(Clone)]
struct Place {
    folder: PathBuf,
    issuer: String,
    resource: String,
    now: fn() -> i64,
    local: fn() -> Result<(), Stopped>,
}

impl Place {
    fn real() -> Result<Self, Stopped> {
        let home = std::env::home_dir().filter(|h| h.is_absolute()).ok_or_else(|| Stopped("No sé cuál es tu carpeta de usuario: falta HOME.".into()))?;
        Ok(Self {
            folder: home.join(".config/stroma/chatgpt"),
            issuer: ISSUER.into(),
            resource: RESOURCE.into(),
            now: || crate::db::Clock::default().now(),
            local: check_local,
        })
    }
    fn file(&self, app: &str) -> PathBuf {
        self.folder.join(format!("{app}.json"))
    }

    /// Only the person can read what is saved, and a cut in the middle leaves the file as it was.
    fn write(&self, path: &Path, text: &str) -> Result<(), Stopped> {
        let next = path.with_extension("new");
        let _ = fs::remove_file(&next);
        let done = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&next).and_then(|mut f| {
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            fs::rename(&next, path)
        });
        done.map_err(|e| Stopped(format!("No pude escribir {}: {e}", path.display())))
    }
    fn save(&self, app: &str, a: &Account) -> Result<(), Stopped> {
        self.write(&self.file(app), &serde_json::to_string(a).unwrap_or_default())
    }

    /// Reads the connection, or an empty one. A file that others can read is not used.
    fn load(&self, app: &str) -> Result<Account, Stopped> {
        let path = self.file(app);
        let shown = path.display();
        let Ok(mut f) = File::open(&path) else { return Ok(Account::default()) };
        // The file that is open, so nobody changes it between the look and the reading...
        let m = f.metadata().map_err(|e| Stopped(format!("No pude leer {shown}: {e}")))?;
        if m.mode() & 0o077 != 0 {
            return stop(format!("Otras personas de esta máquina pueden leer {shown}. Ciérralo con: chmod 600 {shown}"));
        }
        let mut t = String::new();
        f.read_to_string(&mut t).map_err(|e| Stopped(format!("No pude leer {shown}: {e}")))?;
        serde_json::from_str(&t).or_else(|_| stop(format!("{shown} está roto. Bórralo y conecta de nuevo.")))
    }

    /// Only one program at a time renews a connection, because each renewal cancels the one before. It ends when the file is dropped.
    async fn alone(&self, app: &str) -> Result<File, Stopped> {
        let bad = |e: std::io::Error| Stopped(format!("No pude apartar la conexión en {}: {e}", self.folder.display()));
        fs::create_dir_all(&self.folder).map_err(bad)?;
        fs::set_permissions(&self.folder, fs::Permissions::from_mode(0o700)).map_err(bad)?;
        let f = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(self.folder.join(format!("{app}.lock"))).map_err(bad)?;
        loop {
            match f.try_lock() {
                Ok(()) => return Ok(f),
                Err(TryLockError::WouldBlock) => tokio::time::sleep(Duration::from_millis(50)).await,
                Err(TryLockError::Error(e)) => return Err(bad(e)),
            }
        }
    }

    /// The name of this computer for OpenAI: random, always the same, and with nothing about the person.
    fn host(&self) -> Result<String, Stopped> {
        let path = self.folder.join("host");
        if let Ok(t) = fs::read_to_string(&path)
            && t.starts_with("urn:uuid:")
        {
            return Ok(t.trim().into());
        }
        let mut b: [u8; 16] = rand::random();
        b[6] = b[6] & 0x0f | 0x40;
        b[8] = b[8] & 0x3f | 0x80;
        let h = crate::hex::encode(b);
        let made = format!("urn:uuid:{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]);
        self.write(&path, &made)?;
        Ok(made)
    }

    /// The tokens, or the code of the failure. It never repeats what OpenAI sent, which may hold secrets.
    async fn exchange(&self, fields: &[(&str, &str)]) -> Result<Result<Tokens, String>, Stopped> {
        let (status, body) = reach(wire::client()?.post(format!("{}/api/accounts/oauth/token", self.issuer)).form(fields)).await?;
        if status == 200
            && let Ok(t) = serde_json::from_value::<Tokens>(body.clone())
            && !t.access_token.is_empty()
            && !t.refresh_token.is_empty()
        {
            return Ok(Ok(t));
        }
        // The error is a text in OAuth, and an object with a `code` in the rest of the API.
        let code = [text(&body, "/error/code"), text(&body, "/error")].into_iter().find(|c| !c.is_empty());
        match code {
            Some(c) if status < 500 => Ok(Err(c.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(60).collect())),
            _ => stop(format!("OpenAI no pudo dar el acceso ({status}). Prueba en unos minutos.")),
        }
    }

    /// The addresses that OpenAI publishes for its keys and for closing a connection. They must be of the same site.
    async fn published(&self, name: &str) -> Result<String, Stopped> {
        let (_, v) = reach(wire::client()?.get(format!("{}/.well-known/openid-configuration", self.issuer))).await?;
        let url = v[name].as_str().unwrap_or("");
        if url.starts_with(&format!("{}/", self.issuer)) {
            Ok(url.into())
        } else {
            stop(format!("OpenAI no publicó la dirección que hace falta (`{name}`)."))
        }
    }

    /// The renewed connection. When OpenAI says that it ended, the tokens are deleted.
    async fn renew(&self, app: &str, a: Account) -> Result<Account, Stopped> {
        const ENDED: [&str; 6] =
            ["invalid_grant", "invalid_refresh_token", "token_expired", "refresh_token_expired", "refresh_token_invalidated", "refresh_token_reused"];
        let fields = [("grant_type", "refresh_token"), ("client_id", &a.client_id), ("refresh_token", &a.refresh), ("resource", &self.resource)];
        match self.exchange(&fields).await? {
            Ok(t) => {
                let new = Account { access: t.access_token, refresh: t.refresh_token, expires: (self.now)() + t.expires_in, ..a };
                self.save(app, &new)?;
                Ok(new)
            }
            Err(code) => {
                // Any other failure can be of the program and not of the connection, so nothing is lost...
                if ENDED.contains(&code.as_str()) {
                    self.save(app, &a.closed())?;
                }
                stop(format!("La conexión con ChatGPT terminó ({code}). Conecta `{app}` de nuevo."))
            }
        }
    }

    fn allowed(&self, app: &str) -> Result<Account, Stopped> {
        let (a, now) = (self.load(app)?, (self.now)());
        if a.refresh.is_empty() {
            return stop(format!("`{app}` no está conectado a tu ChatGPT. Conéctalo en tu terminal."));
        }
        if a.until <= now || a.until > now + HOURS * 3600 {
            return stop(format!("El permiso para usar tu ChatGPT dura {HOURS} horas y ya terminó. Conecta `{app}` de nuevo en tu terminal."));
        }
        Ok(a)
    }

    /// The access for a request. It fails if this is not the computer of the person, or if they did not give permission today.
    async fn access(&self, app: &str) -> Result<String, Stopped> {
        check_app(app)?;
        (self.local)()?;
        let a = self.allowed(app)?;
        if a.expires - (self.now)() > 120 {
            return Ok(a.access);
        }
        let _door = self.alone(app).await?;
        // Another program may have renewed it while this one waited...
        let again = self.allowed(app)?;
        if again.expires - (self.now)() > 120 {
            return Ok(again.access);
        }
        Ok(self.renew(app, again).await?.access)
    }

    /// Turns what came back into a connection.
    async fn finish(&self, t: &Attempt, back: Back, known: &Account) -> Result<Account, Stopped> {
        match back.error.as_str() {
            "" => {}
            "access_denied" => return stop("No diste permiso. No guardé nada."),
            _ => return stop("OpenAI no hizo la conexión. Prueba de nuevo."),
        }
        let client_id = match (known.client_id.as_str(), back.client_id.as_str()) {
            ("", "") => return stop("OpenAI no terminó de registrar el programa. Prueba de nuevo."),
            ("", new) => new,
            (old, new) if new.is_empty() || new == old => old,
            _ => return stop("La respuesta es para otro programa. No guardé nada."),
        };
        let fields = [
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("code", &back.code),
            ("code_verifier", &t.verifier),
            ("redirect_uri", &t.redirect),
            ("resource", &self.resource),
        ];
        let got = self.exchange(&fields).await?.or_else(|c| stop(format!("OpenAI no aceptó la respuesta ({c}). Prueba de nuevo.")))?;
        let (_, keys) = reach(wire::client()?.get(self.published("jwks_uri").await?)).await?;
        let subject = identity(&got.id_token, &keys, &self.issuer, client_id, &t.nonce, (self.now)())?;
        if !known.subject.is_empty() && known.subject != subject {
            return stop(format!("Entraste con otra cuenta de ChatGPT. Para cambiarla, borra antes la conexión en {}", self.folder.display()));
        }
        if !got.scope.split(' ').any(|s| s == USE_PLAN) {
            return stop("La cuenta entró, pero sin permiso para usar su plan. Hace falta ChatGPT Plus o Pro.");
        }
        let now = (self.now)();
        Ok(Account {
            client_id: client_id.into(),
            subject,
            access: got.access_token,
            refresh: got.refresh_token,
            expires: now + got.expires_in,
            until: now + HOURS * 3600,
        })
    }

    /// `show` receives the address that the person opens in their browser.
    async fn connect(&self, app: &str, show: impl FnOnce(&str)) -> Result<Vec<String>, Stopped> {
        check_app(app)?;
        let _door = self.alone(app).await?;
        let known = self.load(app)?;
        let a = if known.refresh.is_empty() {
            let mut l = TcpListener::bind("127.0.0.1:1455").await;
            if l.is_err() {
                l = TcpListener::bind("127.0.0.1:1457").await;
            }
            let l = l.or_else(|_| stop("Los puertos 1455 y 1457 están ocupados. Cierra el programa que los usa."))?;
            let port = l.local_addr().map_or(1455, |a| a.port());
            let t = Attempt::new(self, app, &known.client_id, port)?;
            show(&t.url);
            let a = self.finish(&t, wait(l, &t.state).await?, &known).await?;
            self.save(app, &a)?;
            a
        } else {
            self.renew(app, Account { until: (self.now)() + HOURS * 3600, ..known }).await?
        };
        let (status, v) = reach(wire::client()?.get(format!("{}/models", self.resource)).bearer_auth(&a.access)).await?;
        if status != 200 {
            return stop(format!("Quedó conectado, pero OpenAI no dijo qué modelos tiene tu cuenta ({status})."));
        }
        Ok(list(&v, "/models").iter().filter(|m| text(m, "/visibility") == "list").map(|m| text(m, "/slug").into()).collect())
    }

    async fn leave(&self, app: &str) -> Result<String, Stopped> {
        check_app(app)?;
        let _door = self.alone(app).await?;
        let a = self.load(app)?;
        if a.refresh.is_empty() {
            return Ok(format!("`{app}` no estaba conectado."));
        }
        let closing = async {
            let url = self.published("revocation_endpoint").await?;
            let fields = [("token", a.refresh.as_str()), ("token_type_hint", "refresh_token"), ("client_id", &a.client_id)];
            Ok::<_, Stopped>(reach(wire::client()?.post(url).form(&fields)).await?.0 == 200)
        };
        let closed = closing.await;
        self.save(app, &a.closed())?;
        Ok(if closed == Ok(true) {
            format!("`{app}` ya no puede usar tu ChatGPT.")
        } else {
            format!("Borré el acceso de esta máquina, pero OpenAI no confirmó. Desconecta `{app}` también en los ajustes de ChatGPT.")
        })
    }
}

/// The name goes in a path and in the screen of OpenAI.
fn check_app(app: &str) -> Result<(), Stopped> {
    let ok = (1..=40).contains(&app.len()) && app.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if ok { Ok(()) } else { stop(format!("`{app}` no sirve de nombre: usa minúsculas sin acentos, números, - y _.")) }
}

/// The status and the JSON, or `null`.
async fn reach(r: reqwest::RequestBuilder) -> Result<(u16, Value), Stopped> {
    let r = r.timeout(Duration::from_secs(60)).send().await.or_else(|_| stop("No hay respuesta de OpenAI. Revisa tu red y prueba de nuevo."))?;
    Ok((r.status().as_u16(), r.json().await.unwrap_or_default()))
}

impl From<Fault> for Stopped {
    fn from(f: Fault) -> Self {
        Self(f.detail)
    }
}

/// Checks that OpenAI signed the identity, for this program and for this attempt. Returns who the person is.
fn identity(token: &str, keys: &Value, issuer: &str, client_id: &str, nonce: &str, now: i64) -> Result<String, Stopped> {
    #[derive(Deserialize)]
    struct Claims {
        sub: String,
        nonce: String,
        exp: i64,
        aud: Value,
    }
    let read = || {
        let head = decode_header(token).ok()?;
        let keys: JwkSet = serde_json::from_value(keys.clone()).ok()?;
        let key = DecodingKey::from_jwk(keys.find(head.kid.as_deref()?)?).ok()?;
        let mut v = Validation::new(Algorithm::RS256);
        v.set_audience(&[client_id]);
        v.set_issuer(&[issuer]);
        v.set_required_spec_claims(&["exp", "aud", "iss", "sub"]);
        // The time is checked below, with the clock of this program...
        v.validate_exp = false;
        let c = decode::<Claims>(token, &key, &v).ok()?.claims;
        let only_us = c.aud.as_array().is_none_or(|a| a.len() == 1);
        (only_us && c.exp > now && !nonce.is_empty() && c.nonce == nonce && !c.sub.is_empty()).then_some(c.sub)
    };
    read().ok_or_else(|| Stopped("La identidad que llegó no es de OpenAI, o no es de este intento. No guardé nada.".into()))
}

/// An attempt that waits for the browser.
struct Attempt {
    url: String,
    redirect: String,
    state: String,
    nonce: String,
    verifier: String,
}

impl Attempt {
    fn new(p: &Place, app: &str, client_id: &str, port: u16) -> Result<Self, Stopped> {
        let redirect = format!("http://127.0.0.1:{port}/auth/callback");
        let (state, nonce, verifier) = (crate::auth::secret(), crate::auth::secret(), crate::auth::secret());
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let host = p.host()?;
        let mut q = vec![("client_id", if client_id.is_empty() { "dynamic_agent_client" } else { client_id })];
        if client_id.is_empty() {
            q.push(("agent_name_hint", app));
        }
        q.extend([
            ("ext_agent_host_id", host.as_str()),
            ("response_type", "code"),
            ("redirect_uri", &redirect),
            ("scope", SCOPES),
            ("resource", &p.resource),
            ("state", &state),
            ("nonce", &nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        // Spaces as `%20`, because the address goes in the query and not in a form...
        let q: Vec<String> = q.iter().map(|(k, v)| format!("{k}={}", crate::http::encode(v))).collect();
        Ok(Self { url: format!("{}/api/accounts/authorize?{}", p.issuer, q.join("&")), redirect, state, nonce, verifier })
    }
}

/// What the browser brought back: the code and the number of client that OpenAI gave to this program.
#[derive(Debug, Default, PartialEq)]
struct Back {
    code: String,
    client_id: String,
    error: String,
}

/// `None` when it does not belong to this attempt. Then the attempt goes on.
fn read_back(query: &str, state: &str) -> Option<Back> {
    let (mut b, mut came) = (Back::default(), None);
    for (k, v) in crate::http::pairs(query.as_bytes()) {
        match k.as_str() {
            "state" if came.is_some() => return None,
            "state" => came = Some(v),
            "code" => b.code = v,
            "client_id" => b.client_id = v,
            "error" => b.error = v,
            _ => {}
        }
    }
    let ours = !state.is_empty() && bool::from(came?.as_bytes().ct_eq(state.as_bytes()));
    (ours && !(b.code.is_empty() && b.error.is_empty())).then_some(b)
}

/// The only page of this program, open while the person answers.
async fn wait(l: TcpListener, state: &str) -> Result<Back, Stopped> {
    use axum::http::Uri;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (tx, state) = (std::sync::Arc::new(Mutex::new(Some(tx))), state.to_string());
    let page = axum::routing::get(move |u: Uri| async move {
        let Some(b) = read_back(u.query().unwrap_or(""), &state) else { return crate::http::text(400, "Esta respuesta no es de este intento.".into()) };
        let said = if b.error.is_empty() { "Listo. Regresa a tu terminal para ver si se conectó." } else { "No se conectó. Regresa a tu terminal." };
        if let Some(tx) = tx.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            let _ = tx.send(b);
        }
        crate::http::text(200, said.into())
    });
    let (end, ended) = tokio::sync::oneshot::channel::<()>();
    let server = axum::serve(l, axum::Router::new().route("/auth/callback", page)).with_graceful_shutdown(async {
        let _ = ended.await;
    });
    let mut server = tokio::spawn(async move { server.await });
    let r = tokio::time::timeout(Duration::from_secs(300), rx).await;
    let _ = end.send(());
    if tokio::time::timeout(Duration::from_secs(1), &mut server).await.is_err() {
        server.abort();
    }
    match r {
        Ok(Ok(b)) => Ok(b),
        _ => stop("Pasaron 5 minutos sin respuesta. Prueba de nuevo."),
    }
}

/// Connects `app` with the ChatGPT of the person at the terminal, or gives another day of permission to a connection that already is there.
/// Returns what to say, with the models of the account.
pub async fn connect(app: &str) -> Result<String, Stopped> {
    check_app(app)?;
    check_local()?;
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return stop("Este comando lo corre una persona en su terminal, no un script ni un agente.");
    }
    let models = Place::real()?
        .connect(app, |url| {
            eprintln!("Abre esta página si tu navegador no la abrió:\n\n{url}\n");
            let open = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
            let quiet = std::process::Stdio::null;
            let _ = std::process::Command::new(open).arg(url).stdin(quiet()).stdout(quiet()).stderr(quiet()).spawn();
        })
        .await?;
    let models = if models.is_empty() { "ninguno".into() } else { models.join(", ") };
    Ok(format!("`{app}` puede usar tu ChatGPT en esta máquina durante {HOURS} horas. Modelos de tu cuenta: {models}."))
}

/// Closes the connection of `app` at OpenAI and deletes its tokens here. Returns what to say.
pub async fn leave(app: &str) -> Result<String, Stopped> {
    Place::real()?.leave(app).await
}

/// The models of OpenAI, paid by the ChatGPT plan of the person who develops. Only on their computer, and only while they are at it.
/// `max_tokens` is not sent, because plans do not accept it.
#[derive(Clone)]
pub struct Plan {
    app: String,
    model: OpenAi,
    at: Option<Place>,
}

impl Plan {
    /// `app` is the name that you gave to [`connect`].
    pub fn new(app: &str, model: &str) -> Self {
        Self { app: app.into(), model: OpenAi::new("", model), at: None }
    }
    /// As in [`OpenAi::effort`].
    pub fn effort(mut self, e: &str) -> Self {
        self.model = self.model.effort(e);
        self
    }
}

impl Provider for Plan {
    async fn answer(&self, req: &Request, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
        let key = |s: Stopped| Fault::new(Reason::Key, s.0);
        let place = self.at.clone().map_or_else(Place::real, Ok).map_err(key)?;
        let token = place.access(&self.app).await.map_err(key)?;
        self.model.with_plan(&format!("{}/responses", place.resource), &token, req, ear).await
    }
}

#[cfg(test)]
#[path = "chatgpt_tests.rs"]
mod tests;
