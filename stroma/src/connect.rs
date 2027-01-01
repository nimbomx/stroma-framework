//! Asks a person for permission to use their account of another service, such as their Google calendar: OAuth 2, on the side of who asks.
//!
//! For programs that ask permission to use yours, see `oauth`.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::Problem;
use crate::client::client;
use crate::command::Secret;
use crate::vault::Vault;

/// How long a person has to answer over there.
const TRIP: i64 = 15 * 60;
const PLACE: &str = "stroma/connect";

/// Why there is no permission.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ConnectError {
    /// What came back was not asked by this account, or too long ago. They can start again.
    #[error("Pasó mucho tiempo, o empezaste con otra cuenta. Intenta conectar otra vez.")]
    NotAsked,
    /// The permission is over: the person took it back, or it expired. They have to connect again.
    #[error("El permiso ya no vale. Conecta la cuenta otra vez.")]
    Ended,
    /// The service does not answer. Try again later.
    #[error("El otro servicio no contesta. Intenta en unos minutos.")]
    Away(String),
    /// The service refused for a reason that only a change in this program or in its settings repairs.
    #[error("El otro servicio no aceptó la conexión.")]
    Refused(String),
}

impl From<ConnectError> for Problem {
    fn from(e: ConnectError) -> Self {
        match &e {
            ConnectError::NotAsked | ConnectError::Ended => Problem::new(409, e.to_string()),
            ConnectError::Away(why) => {
                tracing::warn!("{why}");
                Problem::new(503, e.to_string())
            }
            ConnectError::Refused(why) => Problem::internal(why),
        }
    }
}

/// What the service gave. None of it prints.
#[derive(Debug, Clone)]
pub struct Grant {
    /// For `Authorization: Bearer`, until it expires.
    pub access: Secret,
    /// How many seconds `access` lasts, if the service said it.
    pub expires_in: Option<i64>,
    /// To ask for another `access` later. Keep it sealed with a `Vault`. When `renew` brings one, it takes the place of the one you had.
    pub refresh: Option<Secret>,
    /// What it allows, if the service said it. A person may have allowed less than you asked.
    pub scope: Option<String>,
    /// Who the person is over there, when you asked for `openid`. It came straight from the service.
    pub id_token: Option<Secret>,
}

impl Grant {
    /// The email of the account over there, when you asked for `openid email`. To show it, not to let anybody in.
    pub fn email(&self) -> Option<String> {
        #[derive(Deserialize)]
        struct Card {
            email: String,
        }
        let card = URL_SAFE_NO_PAD.decode(self.id_token.as_ref()?.expose().split('.').nth(1)?).ok()?;
        serde_json::from_slice::<Card>(&card).ok().map(|c| c.email)
    }
}

#[derive(Deserialize)]
struct Said {
    access_token: String,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
    scope: Option<String>,
    id_token: Option<String>,
}

#[derive(Deserialize, Default)]
struct Complaint {
    #[serde(default)]
    error: String,
}

/// One service where people connect their account.
///
/// The `state` that travels is sealed with your vault: it says who asked and until when, and carries the PKCE verifier. So there is nothing to save
/// in the meantime, and nobody can connect their account to the one of somebody else.
///
/// ```
/// # fn e(vault: stroma::vault::Vault, secret: stroma::command::Secret) {
/// use stroma::connect::Connect;
/// let google = Connect::new("https://accounts.google.com/o/oauth2/v2/auth", "https://oauth2.googleapis.com/token", vault)
///     .app("id-de-la-aplicacion", secret)
///     .back("https://tienda.example/calendario/listo")
///     .scope("https://www.googleapis.com/auth/calendar.events")
///     // Google only gives `refresh` with these two.
///     .with("access_type", "offline")
///     .with("prompt", "consent");
/// # }
/// ```
#[derive(Clone)]
pub struct Connect {
    ask: String,
    token: String,
    vault: Vault,
    id: String,
    secret: Secret,
    back: String,
    extra: Vec<(String, String)>,
}

impl Connect {
    /// `ask` is where the person gives permission and `token` where the program exchanges it. Both come from a setting or a constant, and a test
    /// puts there those of `testing::Fake`.
    pub fn new(ask: &str, token: &str, vault: Vault) -> Self {
        Self { ask: ask.into(), token: token.into(), vault, id: String::new(), secret: Secret::new(""), back: String::new(), extra: vec![] }
    }
    /// What the service gave you when you registered your program.
    pub fn app(mut self, id: &str, secret: Secret) -> Self {
        (self.id, self.secret) = (id.into(), secret);
        self
    }
    /// The address of yours where the person comes back. Write it exactly the same in the console of the service.
    pub fn back(mut self, url: &str) -> Self {
        self.back = url.into();
        self
    }
    /// What you ask for, separated by spaces. Ask for the least that works.
    pub fn scope(self, scope: &str) -> Self {
        self.with("scope", scope)
    }
    /// Something else that this service wants in the address where it asks.
    pub fn with(mut self, name: &str, value: &str) -> Self {
        self.extra.push((name.into(), value.into()));
        self
    }

    /// Where to send the person, with `http::see_other` from a link or `http::leave` from a form. `who` is the account of yours that asks, and `now`
    /// comes from `Db::now`.
    pub fn start(&self, who: &str, now: i64) -> Result<String, ConnectError> {
        let verifier = crate::auth::secret();
        let state = self.vault.seal(PLACE, &format!("{}.{verifier}.{}.{who}", now + TRIP, self.id));
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let fixed = [
            ("client_id", self.id.as_str()),
            ("redirect_uri", &self.back),
            ("response_type", "code"),
            ("state", &state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ];
        url::Url::parse_with_params(&self.ask, fixed.into_iter().chain(self.extra.iter().map(|(k, v)| (k.as_str(), v.as_str()))))
            .map(Into::into)
            .map_err(|e| ConnectError::Refused(format!("la dirección del permiso: {e}")))
    }

    /// The person came back with `code` and `state`. `who` is the account that is in now.
    pub async fn finish(&self, who: &str, code: &str, state: &str, now: i64) -> Result<Grant, ConnectError> {
        let open = self.vault.open(PLACE, state).map_err(|_| ConnectError::NotAsked)?;
        let (until, rest) = open.expose().split_once('.').ok_or(ConnectError::NotAsked)?;
        let (verifier, rest) = rest.split_once('.').ok_or(ConnectError::NotAsked)?;
        if rest.strip_prefix(&self.id).and_then(|r| r.strip_prefix('.')) != Some(who) || !until.parse::<i64>().is_ok_and(|t| now <= t) {
            return Err(ConnectError::NotAsked);
        }
        self.trade(&[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", &self.back), ("code_verifier", verifier)]).await
    }

    /// Another `access`, with the `refresh` that you kept.
    pub async fn renew(&self, refresh: &Secret) -> Result<Grant, ConnectError> {
        self.trade(&[("grant_type", "refresh_token"), ("refresh_token", refresh.expose())]).await
    }

    async fn trade(&self, fields: &[(&str, &str)]) -> Result<Grant, ConnectError> {
        let own = [("client_id", self.id.as_str()), ("client_secret", self.secret.expose())];
        let fields: Vec<_> = own.iter().chain(fields).collect();
        // Without the address or the body: what they say could carry a key...
        let away = |e: reqwest::Error| ConnectError::Away(format!("el servicio de permisos no contesta: {}", e.without_url()));
        let r = client().post(&self.token).header("accept", "application/json").form(&fields).send().await.map_err(away)?;
        let status = r.status();
        let body = r.bytes().await.map_err(away)?;
        if status.is_success()
            && let Ok(s) = serde_json::from_slice::<Said>(&body)
        {
            return Ok(Grant {
                access: Secret::new(s.access_token),
                expires_in: s.expires_in,
                refresh: s.refresh_token.map(Secret::new),
                scope: s.scope,
                id_token: s.id_token.map(Secret::new),
            });
        }
        if status.is_server_error() || matches!(status.as_u16(), 408 | 429) {
            return Err(ConnectError::Away(format!("el servicio de permisos contestó {}", status.as_u16())));
        }
        let Complaint { error } = serde_json::from_slice(&body).unwrap_or_default();
        if error == "invalid_grant" {
            return Err(ConnectError::Ended);
        }
        let error: String = error.chars().filter(|c| c.is_ascii_graphic()).take(60).collect();
        Err(ConnectError::Refused(format!("el servicio de permisos contestó {} {error}", status.as_u16())))
    }
}
