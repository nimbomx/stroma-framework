//! Trabajar con otras empresas: llamarlas, recibir sus avisos, mandar a la persona a pagar y pedirle permiso para usar su cuenta.

use stroma::auth::Identity;
use stroma::axum::body::Bytes;
use stroma::axum::http::HeaderMap;
use stroma::axum::response::Response;
use stroma::client::{client, reqwest};
use stroma::command::Secret;
use stroma::connect::{Connect, ConnectError};
use stroma::db::{self, Migrations, migrate};
use stroma::prelude::*;
use stroma::serde_json::{Value, json};
use stroma::testing::{Fake, Web, databases};
use stroma::vault::Vault;
use stroma::{http, webhook};

#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(503, "El servicio de pagos no contesta. Intenta en unos minutos.")]
    SinPagos,
    #[fail(401, "La firma no coincide.")]
    Firma,
    #[fail(from)]
    Permiso(ConnectError),
    #[fail(from)]
    Base(db::Error),
}
impl From<reqwest::Error> for Fallo {
    fn from(e: reqwest::Error) -> Self {
        stroma::tracing::warn!("pagos: {}", e.without_url());
        Self::SinPagos
    }
}

pub fn tablas() -> Migrations {
    Migrations::new("servicios")
        .step("avisos", "CREATE TABLE avisos (id TEXT PRIMARY KEY, pedido TEXT NOT NULL)")
        .step("calendarios", "CREATE TABLE calendarios (cuenta {int} PRIMARY KEY, correo TEXT NOT NULL, permiso TEXT NOT NULL)")
}

/// La empresa que cobra. `url` viene de los ajustes, y en la prueba es la de un servicio de mentira.
#[derive(Clone)]
pub struct Pagos {
    pub url: String,
    pub clave: Secret,
    /// Con el que firma sus avisos.
    pub firma: Secret,
}

#[data]
struct Pagina {
    url: String,
}

impl Pagos {
    /// La dirección donde la persona paga.
    pub async fn cobrar(&self, pedido: i64, centavos: i64) -> Result<String, Fallo> {
        let campos = [("mode", "payment"), ("client_reference_id", &pedido.to_string()), ("amount", &centavos.to_string())];
        let r = client().post(format!("{}/checkout/sessions", self.url)).bearer_auth(self.clave.expose()).form(&campos).send().await?;
        Ok(r.error_for_status()?.json::<Pagina>().await?.url)
    }
}

pub struct Tienda {
    pub db: Db,
    pub pagos: Pagos,
}

/// Lo que se cobra
#[api]
impl Tienda {
    /// El botón de pagar.
    #[post("/pedidos/{id}/pagar")]
    async fn pagar(&self, id: i64) -> Result<Response, Fallo> {
        Ok(http::leave(&self.pagos.cobrar(id, 25_000).await?))
    }

    /// Un aviso de la empresa de pagos.
    #[post("/avisos/pagos")]
    async fn aviso(&self, #[extract] h: HeaderMap, #[extract] cuerpo: Bytes) -> Result<(), Fallo> {
        let firma = http::head(&h, "stripe-signature").unwrap_or("");
        if !webhook::stripe(&self.pagos.firma, firma, &cuerpo, self.db.now()) {
            return Err(Fallo::Firma);
        }
        let v: Value = stroma::serde_json::from_slice(&cuerpo).unwrap_or_default();
        let (aviso, pedido) = (v["id"].as_str().unwrap_or_default(), v["data"]["object"]["client_reference_id"].as_str().unwrap_or_default());
        // El mismo aviso puede llegar dos veces.
        sql!("INSERT INTO avisos (id, pedido) VALUES ({aviso}, {pedido}) ON CONFLICT DO NOTHING").exec(&self.db).await?;
        Ok(())
    }
}

/// El calendario de Google de cada persona.
#[derive(Clone)]
pub struct Calendarios {
    pub db: Db,
    pub boveda: Vault,
    pub google: Connect,
}

fn lugar(cuenta: i64) -> String {
    format!("calendarios/{cuenta}")
}

impl Calendarios {
    /// Una clave que sirve ahora, para llamar a Google.
    pub async fn clave(&self, cuenta: i64) -> Result<Option<Secret>, Fallo> {
        let Some(cifrado) = sql!("SELECT permiso FROM calendarios WHERE cuenta = {cuenta}").scalar_opt::<String>(&self.db).await? else { return Ok(None) };
        // Con otra llave en el servidor ya no abre: la persona conecta de nuevo.
        let permiso = self.boveda.open(&lugar(cuenta), &cifrado).map_err(|_| ConnectError::Ended)?;
        Ok(Some(self.google.renew(&permiso).await?.access))
    }
}

/// Conectar el calendario
#[api(guard = Identity)]
impl Calendarios {
    /// La liga «Conectar mi calendario».
    #[get("/calendario/conectar")]
    async fn conectar(&self, yo: Identity) -> Result<Response, Fallo> {
        Ok(http::see_other(&self.google.start(&yo.user.id.to_string(), self.db.now())?))
    }

    /// Aquí regresa Google, con `code` o con que la persona dijo que no.
    #[get("/calendario/listo")]
    async fn listo(&self, yo: Identity, code: Option<String>, state: Option<String>) -> Result<Response, Fallo> {
        let (Some(code), Some(state)) = (code, state) else { return Ok(http::see_other("/calendario")) };
        let cuenta = yo.user.id;
        let dio = self.google.finish(&cuenta.to_string(), &code, &state, self.db.now()).await?;
        let permiso = dio.refresh.as_ref().ok_or(ConnectError::Ended)?;
        let (correo, permiso) = (dio.email().unwrap_or_default(), self.boveda.seal(&lugar(cuenta), permiso.expose()));
        sql!(
            "INSERT INTO calendarios (cuenta, correo, permiso) VALUES ({cuenta}, {correo}, {permiso})
             ON CONFLICT (cuenta) DO UPDATE SET correo = excluded.correo, permiso = excluded.permiso"
        )
        .exec(&self.db)
        .await?;
        Ok(http::see_other("/calendario"))
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn paga_y_recibe_el_aviso_una_vez() {
    for db in databases("servicios_pagos").await {
        migrate(&db, &[tablas()]).await.unwrap();
        let stripe = Fake::start().await;
        let pagos = Pagos { url: stripe.url().into(), clave: Secret::new("clave"), firma: Secret::new("firma") };
        let web = Web::new(App::new("Tienda").mount("/", Tienda { db: db.clone(), pagos: pagos.clone() }));
        assert_eq!(web.post("/pedidos/7/pagar").send().await.status, 503);

        stripe.answer("POST /checkout/sessions", 200, json!({ "url": "https://pagos.test/c/1?a=1&b=2" }));
        let r = web.post("/pedidos/7/pagar").send().await;
        assert!(r.status == 200 && r.text().contains("0;url=https://pagos.test/c/1?a=1&amp;b=2"), "{}", r.text());
        let pidio = stripe.asked().pop().unwrap();
        assert_eq!((pidio.field("client_reference_id").as_str(), pidio.header("authorization")), ("7", "Bearer clave"));

        let cuerpo = json!({ "id": "evt_1", "data": { "object": { "client_reference_id": "7" } } }).to_string();
        let hora = db.now().to_string();
        let firma = webhook::sign(&pagos.firma, &[hora.as_bytes(), b".", cuerpo.as_bytes()]);
        let avisa = async |firma: &str| {
            let r = web.post("/avisos/pagos").header("stripe-signature", format!("t={hora},v1={firma}"));
            r.bytes("application/json", cuerpo.clone()).send().await.status
        };
        assert_eq!((avisa(&firma).await, avisa(&firma).await, avisa("otra").await), (204, 204, 401));
        assert_eq!(sql!("SELECT count(*) FROM avisos").scalar::<i64>(&db).await.unwrap(), 1);
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn conecta_su_calendario_y_no_el_de_otra_persona() {
    let db = Db::memory().await;
    migrate(&db, &[tablas()]).await.unwrap();
    let google = Fake::start().await;
    let boveda: Vault = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff".parse().unwrap();
    let conecta = Connect::new(&format!("{}/permiso", google.url()), &format!("{}/token", google.url()), boveda.clone())
        .app("mi-app", Secret::new("secreto"))
        .back("https://tienda.test/calendario/listo")
        .scope("calendario");
    let c = Calendarios { db: db.clone(), boveda, google: conecta };

    let va = c.google.start("1", db.now()).unwrap();
    let campos = http::pairs(va.split_once('?').unwrap().1.as_bytes());
    let campo = |n: &str| campos.iter().find(|p| p.0 == n).unwrap().1.clone();
    assert_eq!((campo("scope").as_str(), campo("code_challenge_method").as_str()), ("calendario", "S256"));
    let state = campo("state");

    // Otra cuenta, otro texto o muy tarde: ni siquiera se le pregunta a Google.
    for (quien, state, ahora) in [("2", state.as_str(), db.now()), ("1", "s1.x.y", db.now()), ("1", &state, db.now() + 901)] {
        assert_eq!(c.google.finish(quien, "codigo", state, ahora).await.unwrap_err(), ConnectError::NotAsked);
    }
    assert!(google.asked().is_empty());

    google.answer(
        "POST /token",
        200,
        json!({ "access_token": "a", "refresh_token": "r", "expires_in": 3600, "id_token": "x.eyJlbWFpbCI6ImFuYUB1bm8uZXhhbXBsZSJ9.y" }),
    );
    let dio = c.google.finish("1", "codigo", &state, db.now()).await.unwrap();
    assert_eq!((dio.email().as_deref(), dio.refresh.as_ref().unwrap().expose()), (Some("ana@uno.example"), "r"));
    assert!(!format!("{dio:?}").contains("eyJ"));
    let pidio = google.asked().pop().unwrap();
    assert_eq!((pidio.field("code").as_str(), pidio.field("code_verifier").len(), pidio.field("client_secret").as_str()), ("codigo", 64, "secreto"));

    let permiso = c.boveda.seal(&lugar(1), "r");
    sql!("INSERT INTO calendarios (cuenta, correo, permiso) VALUES (1, 'ana@uno.example', {permiso})").exec(&db).await.unwrap();
    assert_eq!(c.clave(1).await.unwrap().unwrap().expose(), "a");
    assert!(c.clave(2).await.unwrap().is_none());
    google.answer("POST /token", 400, json!({ "error": "invalid_grant" }));
    assert!(matches!(c.clave(1).await, Err(Fallo::Permiso(ConnectError::Ended))));
    google.answer("POST /token", 401, json!({ "error": "invalid_client" }));
    assert!(matches!(c.clave(1).await, Err(Fallo::Permiso(ConnectError::Refused(_)))));
    google.answer("POST /token", 502, json!({}));
    assert!(matches!(c.clave(1).await, Err(Fallo::Permiso(ConnectError::Away(_)))));
}
