use axum::http::{HeaderMap, HeaderValue, Method, header};
use axum::response::{IntoResponse, Response};

use super::{Accounts, Fault, Identity, NewToken, Token, User};
use crate::{Problem, Validate, Validator, api, data, http};

/// The data to sign up.
#[data]
#[allow(missing_docs)]
pub struct SignUp {
    pub correo: String,
    pub nombre: String,
    pub clave: String,
}
impl Validate for SignUp {
    fn validate(&self, v: &mut Validator) {
        v.text("nombre", &self.nombre, 100);
    }
}

/// The data to sign in.
#[data]
#[allow(missing_docs)]
pub struct SignIn {
    pub correo: String,
    pub clave: String,
}

/// A change of password by someone who knows the current one.
#[data]
#[allow(missing_docs)]
pub struct ChangePassword {
    pub actual: String,
    pub nueva: String,
}

/// Someone forgot their password.
#[data]
#[allow(missing_docs)]
pub struct Forgot {
    pub correo: String,
}

/// A new password with the key that arrived.
#[data]
#[allow(missing_docs)]
pub struct Reset {
    pub llave: String,
    pub nueva: String,
}

/// What a new token is for.
#[data]
#[allow(missing_docs)]
pub struct TokenRequest {
    pub nombre: String,
    pub permisos: Vec<String>,
    /// 90 si falta, y 0 para que no venza.
    pub dias: Option<i64>,
    /// La contraseña actual de la persona, necesaria para emitir el token.
    pub clave: String,
}
impl Validate for TokenRequest {
    fn validate(&self, v: &mut Validator) {
        v.text("nombre", &self.nombre, 100).check("dias", (0..=3650).contains(&self.dias.unwrap_or(90)), "va de 0 a 3650");
    }
}

/// The routes of the accounts: sign up, sign in, passwords and tokens. Mount it, for example on `/cuenta`.
pub struct Api(Accounts);

impl Api {
    /// Over the accounts of the application.
    pub fn new(accounts: &Accounts) -> Self {
        Self(accounts.clone())
    }

    fn here(&self, h: &HeaderMap) -> Result<(), Problem> {
        if self.0.same_origin(h) { Ok(()) } else { Err(Problem::new(403, "La petición viene de otro sitio.")) }
    }

    /// Signed in by a person, and not by a token: a token must not make others or change the password.
    async fn person(&self, m: &Method, h: &HeaderMap) -> Result<Identity, Problem> {
        let who = self.0.identify(m, h).await?;
        if who.token_id.is_none() { Ok(who) } else { Err(Problem::new(403, "Esto necesita que inicies sesión.")) }
    }

    async fn welcome(&self, status: u16, key: String) -> Result<Response, Problem> {
        let who = self.0.session(&key).await?.ok_or(Fault::Unavailable)?;
        Ok(self.with_cookie(http::json(status, &who.user), &key))
    }

    fn with_cookie(&self, mut r: Response, key: &str) -> Response {
        if let Ok(v) = HeaderValue::from_str(&self.0.cookie(key)) {
            r.headers_mut().insert(header::SET_COOKIE, v);
        }
        r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        r
    }
}

/// Cuentas
#[api]
impl Api {
    /// Crea tu cuenta y abre una sesión.
    #[post("/registro", status = 201)]
    async fn registro(&self, #[extract] h: HeaderMap, entrada: SignUp) -> Result<Response, Problem> {
        self.here(&h)?;
        let role = self.0.rules.sign_up.clone().ok_or_else(|| Problem::new(404, "El registro está cerrado."))?;
        // Whoever signs up alone must not take the place of the first account...
        if self.0.pending().await? {
            return Err(Fault::NotSetUp.into());
        }
        let u = self.0.create(&entrada.correo, &entrada.nombre, &role, &entrada.clave, false).await?;
        self.welcome(201, self.0.open_session(u.id).await?).await
    }

    /// Abre una sesión.
    #[post("/entrar")]
    async fn entrar(&self, #[extract] h: HeaderMap, entrada: SignIn) -> Result<Response, Problem> {
        self.here(&h)?;
        self.welcome(200, self.0.sign_in(&entrada.correo, &entrada.clave).await?).await
    }

    /// Cierra la sesión.
    #[post("/salir", status = 204)]
    async fn salir(&self, #[extract] h: HeaderMap) -> Result<Response, Problem> {
        self.here(&h)?;
        if let Some(k) = self.0.session_key(&h) {
            self.0.sign_out(k).await?;
        }
        Ok(self.with_cookie(http::empty(204).into_response(), ""))
    }

    /// Quién eres.
    #[get("/yo")]
    async fn yo(&self, #[extract] m: Method, #[extract] h: HeaderMap) -> Result<User, Problem> {
        Ok(self.0.identify(&m, &h).await?.user)
    }

    /// Cambia tu contraseña y cierra todas tus sesiones y tokens.
    #[post("/clave", status = 204)]
    async fn clave(&self, #[extract] m: Method, #[extract] h: HeaderMap, entrada: ChangePassword) -> Result<Response, Problem> {
        let who = self.person(&m, &h).await?;
        self.0.change_password(&who.user, &entrada.actual, &entrada.nueva).await?;
        Ok(self.with_cookie(http::empty(204).into_response(), ""))
    }

    /// Manda una llave para cambiar la contraseña. Contesta igual si la cuenta no existe.
    #[post("/olvide")]
    async fn olvide(&self, entrada: Forgot) -> Result<(), Problem> {
        Ok(self.0.forgot_password(&entrada.correo).await?)
    }

    /// Cambia la contraseña con la llave que llegó.
    #[post("/restablecer")]
    async fn restablecer(&self, entrada: Reset) -> Result<(), Problem> {
        Ok(self.0.reset_password(&entrada.llave, &entrada.nueva).await?)
    }

    /// Tus tokens, sin su secreto.
    #[get("/tokens")]
    async fn tokens(&self, #[extract] m: Method, #[extract] h: HeaderMap) -> Result<Vec<Token>, Problem> {
        Ok(self.0.tokens(self.person(&m, &h).await?.user.id).await?)
    }

    /// Crea un token con tu contraseña actual. Su secreto se ve solo esta vez.
    #[post("/tokens", status = 201)]
    async fn nuevo_token(&self, #[extract] m: Method, #[extract] h: HeaderMap, entrada: TokenRequest) -> Result<NewToken, Problem> {
        let who = self.person(&m, &h).await?;
        if who.user.temporary {
            return Err(Problem::new(403, "Primero cambia tu contraseña temporal."));
        }
        let generation = self.0.confirm_generation(&who.user, &entrada.clave, self.0.session_key(&h).unwrap_or("")).await?;
        let days = Some(entrada.dias.unwrap_or(90)).filter(|d| *d > 0);
        Ok(self.0.create_token_at_generation(&who, &entrada.nombre, &entrada.permisos, days, generation).await?)
    }

    /// Borra un token.
    #[delete("/tokens/{id}")]
    async fn borrar_token(&self, #[extract] m: Method, #[extract] h: HeaderMap, id: i64) -> Result<(), Problem> {
        Ok(self.0.delete_token(self.person(&m, &h).await?.user.id, id).await?)
    }
}
