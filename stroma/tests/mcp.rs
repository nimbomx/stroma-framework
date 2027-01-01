//! The MCP server with each door, and an agent that connects from zero and loses its access in every way it should.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use stroma::auth::{self, Accounts, Identity, Rules};
use stroma::db::migrate;
use stroma::mcp::{Mcp, Open, Token};
use stroma::oauth::{self, Login, Scope};
use stroma::prelude::*;
use stroma::testing::{Answer, Call, Web, databases};
use stroma::tools::Tools;

struct Cosas;
/// Cosas
#[api(tools)]
impl Cosas {
    /// Suma dos números.
    #[get("/suma")]
    async fn sumar(
        &self,
        /// El primero.
        a: i64,
        b: i64,
    ) -> i64 {
        a + b
    }
    /// Dice qué hay.
    #[get("/cosas")]
    #[tool(scope = "ver")]
    async fn lista(&self) -> String {
        "tres".into()
    }
    /// Borra todo.
    #[delete("/cosas")]
    #[tool(scope = "borrar")]
    async fn borrar(&self) -> String {
        "borrado".into()
    }
}

struct Yo;
#[tools(guard = Identity)]
impl Yo {
    /// Dice quién eres.
    #[tool]
    async fn quien(&self, yo: Identity) -> String {
        format!("{} por {}", yo.token, yo.user.name)
    }
}

/// A request with the protocol of 2026-07-28.
fn pedir(web: &Web, metodo: &str, mut params: Value) -> Call {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": {"name": "prueba", "version": "1"},
    });
    let c = web.post("/mcp").header("accept", "application/json, text/event-stream").header("mcp-protocol-version", "2026-07-28").header("mcp-method", metodo);
    let c = match params["name"].as_str() {
        Some(n) => c.header("mcp-name", n),
        None => c,
    };
    c.json(json!({"jsonrpc": "2.0", "id": 1, "method": metodo, "params": params}))
}
fn usar(web: &Web, nombre: &str, args: Value) -> Call {
    pedir(web, "tools/call", json!({"name": nombre, "arguments": args}))
}

#[tokio::test]
async fn un_servidor_abierto() {
    let web = Web::new(App::new("Cosas").mount("/", Cosas).merge(Mcp::new("Cosas", Cosas.tools(), Open).at("/mcp")));
    let r = pedir(&web, "tools/list", json!({})).send().await;
    let t = &r.json::<Value>()["result"]["tools"];
    assert_eq!(t.as_array().unwrap().len(), 1, "{}", r.text());
    assert_eq!((&t[0]["name"], &t[0]["annotations"]["readOnlyHint"]), (&json!("sumar"), &json!(true)));
    assert_eq!(t[0]["inputSchema"]["properties"]["a"]["description"], "El primero.");
    let r = usar(&web, "sumar", json!({"a": 2, "b": 3})).send().await;
    assert_eq!(r.json::<Value>()["result"]["content"][0]["text"], "5");
    assert!(usar(&web, "borrar", json!({})).send().await.text().contains("No existe la herramienta"));
    // Another web page cannot use it through the browser...
    assert!(usar(&web, "sumar", json!({"a": 1, "b": 1})).header("host", "malo.test").send().await.status >= 400);
    assert!(usar(&web, "sumar", json!({"a": 1, "b": 1})).header("origin", "https://malo.test").send().await.status >= 400);

    // A client with the older protocol works too...
    let viejo = |j: Value| web.post("/mcp").header("accept", "application/json, text/event-stream").json(j).send();
    let r = viejo(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"x","version":"1"}}})).await;
    assert_eq!((r.status, &r.json::<Value>()["result"]["protocolVersion"]), (200, &json!("2025-11-25")));
    assert_eq!(viejo(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await.status, 202);
    let r = viejo(json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"sumar","arguments":{"a":4,"b":3}}})).await;
    assert!(r.text().contains(r#""text":"7""#), "{}", r.text());
}

#[tokio::test]
async fn un_servidor_con_token() {
    let puerta = |s: &str| Token { secret: s.into(), scopes: vec!["borrar".into()] };
    let web = Web::new(App::new("Cosas").merge(Mcp::new("Cosas", Cosas.tools(), puerta("abc")).at("/mcp")));
    let r = usar(&web, "borrar", json!({})).send().await;
    assert_eq!((r.status, r.header("www-authenticate")), (401, "Bearer"));
    assert!(usar(&web, "borrar", json!({})).header("authorization", "Bearer abc").send().await.text().contains("borrado"));
    let l = pedir(&web, "tools/list", json!({})).header("authorization", "Bearer abc").send().await.text();
    assert!(l.contains("borrar") && !l.contains("lista"));
    let web = Web::new(App::new("Cosas").merge(Mcp::new("Cosas", Cosas.tools(), puerta("")).at("/mcp")));
    assert_eq!(usar(&web, "borrar", json!({})).header("authorization", "Bearer ").send().await.status, 401);
}

const SITIO: &str = "https://tienda.test";
const REGRESO: &str = "http://127.0.0.1:4000/cb";
const PRUEBA: &str = "una-prueba-larga-que-solo-conoce-el-agente-1234567890";

struct Agente<'a> {
    web: &'a Web,
    cliente: String,
    galleta: String,
}

impl Agente<'_> {
    fn solicitud(&self, permisos: &str) -> String {
        use base64::Engine;
        let reto = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(PRUEBA));
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("response_type", "code"),
                ("client_id", &self.cliente),
                ("redirect_uri", REGRESO),
                ("code_challenge", &reto),
                ("code_challenge_method", "S256"),
                ("state", "xyz"),
            ])
            .extend_pairs([("scope", permisos), ("resource", "https://tienda.test/mcp")])
            .finish()
    }
    fn formulario(&self, ruta: &str, campos: &[(&str, &str)]) -> Call {
        self.web.post(ruta).header("origin", SITIO).header("cookie", &self.galleta).form(campos)
    }
    async fn aprobar(&self, pide: &str, marca: &[&str]) -> String {
        let q = self.solicitud(pide);
        let mut f = vec![("decision", "aprobar"), ("solicitud", q.as_str())];
        f.extend(marca.iter().map(|m| ("permiso", *m)));
        let r = self.formulario("/oauth/autorizar", &f).send().await;
        let a = r.header("location");
        assert!(a.starts_with("http://127.0.0.1:4000/cb?code=") && a.contains("&state=xyz&iss=https%3A%2F%2Ftienda.test"), "{a} {}", r.text());
        a.split(['=', '&']).nth(1).unwrap().into()
    }
    async fn canjear(&self, codigo: &str, prueba: &str) -> Answer {
        let f = [("grant_type", "authorization_code"), ("client_id", &self.cliente), ("code", codigo), ("redirect_uri", REGRESO), ("code_verifier", prueba)];
        self.formulario("/oauth/token", &f).send().await
    }
    async fn refrescar(&self, cliente: &str, llave: &str) -> Answer {
        self.formulario("/oauth/token", &[("grant_type", "refresh_token"), ("client_id", cliente), ("refresh_token", llave)]).send().await
    }
    async fn usar(&self, herramienta: &str, token: &str) -> Answer {
        usar(self.web, herramienta, json!({})).header("host", "tienda.test").header("authorization", format!("Bearer {token}")).send().await
    }
}

fn dato(r: &Answer, campo: &str) -> String {
    r.json::<Value>()[campo].as_str().unwrap_or_else(|| panic!("{}", r.text())).into()
}

#[tokio::test]
async fn un_agente_se_conecta_con_la_cuenta_de_una_persona() {
    for db in databases("oauth").await {
        migrate(&db, &[auth::migrations(), oauth::migrations()]).await.unwrap();
        let cuentas = Accounts::new(&db, Rules::new(SITIO).role("dueño", &["ver", "borrar"]).role("cliente", &["ver"]));
        let login = Login::new(&cuentas, "Tienda", "/mcp", vec![Scope::new("ver", "Ver tus cosas"), Scope::new("borrar", "Borrar tus cosas").only_if_asked()]);
        let caja = Cosas.tools().add(Yo);
        let web = Web::new(App::new("Tienda").merge(login.site()).merge(Mcp::new("Tienda", caja, login).origin(SITIO).at("/mcp")));
        let ana = cuentas.create("ana@uno.example", "Ana", "dueño", "una clave larga", false).await.unwrap();
        let mut a = Agente { web: &web, cliente: String::new(), galleta: String::new() };

        // Without a token, the answer says where to look, and each address leads to the next...
        let r = usar(&web, "lista", json!({})).header("host", "tienda.test").send().await;
        assert_eq!(r.status, 401);
        assert!(r.header("www-authenticate").contains(r#"scope="ver", resource_metadata="https://tienda.test/.well-known/oauth-protected-resource/mcp""#));
        assert_eq!(dato(&web.get("/.well-known/oauth-protected-resource/mcp").send().await, "resource"), "https://tienda.test/mcp");
        assert_eq!(dato(&web.get("/.well-known/oauth-authorization-server").send().await, "registration_endpoint"), "https://tienda.test/oauth/registro");
        assert_eq!(web.post("/oauth/registro").json(json!({"redirect_uris": ["http://malo.test/cb"]})).send().await.status, 400);
        let alta = web.post("/oauth/registro").json(json!({"client_name": "<b>Bot</b>", "redirect_uris": ["http://127.0.0.1/cb"]})).send().await;
        assert_eq!(alta.status, 201);
        a.cliente = dato(&alta, "client_id");

        // Bad requests: another address stays here, and the rest goes back to the client...
        let q = a.solicitud("ver");
        let pagina = |q: String, g: &str| web.get(&format!("/oauth/autorizar?{q}")).header("cookie", g).send();
        assert_eq!(pagina(q.replace("127.0.0.1", "malo.test"), "").await.status, 400);
        assert!(pagina(q.replace("S256", "plain"), "").await.header("location").contains("error=invalid_request"));
        assert!(pagina(q.replace("tienda.test", "otra.test"), "").await.header("location").contains("error=invalid_target"));

        // The person signs in and sees who asks and where it goes...
        assert!(pagina(q.clone(), "").await.text().contains(r#"name="clave""#));
        let entra = |clave: &'static str| a.formulario("/oauth/entrar", &[("correo", "ana@uno.example"), ("clave", clave), ("solicitud", &q)]);
        assert_eq!(entra("mala").send().await.status, 401);
        assert_eq!(entra("una clave larga").header("origin", "https://malo.test").send().await.status, 403);
        let r = entra("una clave larga").send().await;
        assert!(r.status == 303 && r.header("location").starts_with("/oauth/autorizar?response_type=code&"));
        a.galleta = r.header("set-cookie").split(';').next().unwrap().into();
        let hoja = pagina(q.clone(), &a.galleta).await;
        assert_eq!((hoja.status, hoja.header("referrer-policy")), (200, "same-origin"));
        assert!(hoja.header("content-security-policy").contains("frame-ancestors 'none'"));
        let t = hoja.text();
        assert!(t.contains("&lt;b&gt;Bot") && !t.contains("<b>Bot") && t.contains("http://127.0.0.1:4000"));
        assert!(t.contains("Ver tus cosas") && !t.contains("Borrar tus cosas"));
        let si = [("decision", "aprobar"), ("permiso", "ver"), ("solicitud", q.as_str())];
        assert_eq!(a.formulario("/oauth/autorizar", &si).header("origin", "https://malo.test").send().await.status, 403);
        assert!(a.formulario("/oauth/autorizar", &[("decision", "negar"), ("solicitud", &q)]).send().await.header("location").contains("error=access_denied"));

        // A permission that was not asked for is not given, and a wrong verifier burns the code...
        let malo = a.aprobar("ver", &["ver"]).await;
        assert_eq!(a.canjear(&malo, "otra-prueba-larga-que-no-es-la-del-agente-1234567890").await.status, 400);
        assert_eq!(a.canjear(&malo, PRUEBA).await.status, 400);
        let codigo = a.aprobar("ver", &["ver", "borrar"]).await;
        let dado = a.canjear(&codigo, PRUEBA).await;
        assert_eq!((dado.status, dato(&dado, "scope")), (200, "ver".into()));
        let acceso = dato(&dado, "access_token");
        assert!(a.usar("lista", &acceso).await.text().contains("tres"));
        assert!(a.usar("quien", &acceso).await.text().contains("<b>Bot</b> por Ana"));

        // Without the permission, the client learns which one to ask for...
        let falta = a.usar("borrar", &acceso).await;
        assert!(falta.status == 403 && falta.header("www-authenticate").contains(r#"error="insufficient_scope""#));
        let mas = a.canjear(&a.aprobar("ver borrar", &["ver", "borrar"]).await, PRUEBA).await;
        let total = dato(&mas, "access_token");
        assert!(a.usar("borrar", &total).await.text().contains("borrado"));
        assert_eq!(a.usar("lista", &acceso).await.status, 401);

        // The role rules over what was approved...
        cuentas.update(ana.id, "cliente", true, None).await.unwrap();
        let negado = a.usar("borrar", &total).await;
        assert!(negado.status == 200 && !negado.text().contains("borrado"));
        cuentas.update(ana.id, "dueño", true, None).await.unwrap();

        // A refresh token works once. Using it again disconnects the agent...
        let llave = dato(&mas, "refresh_token");
        let nuevo = a.refrescar(&a.cliente, &llave).await;
        let fresco = dato(&nuevo, "access_token");
        assert!(a.usar("lista", &fresco).await.text().contains("tres"));
        assert_eq!(a.refrescar("otro", &dato(&nuevo, "refresh_token")).await.status, 400);
        assert_eq!(a.refrescar(&a.cliente, &llave).await.status, 400);
        assert_eq!(a.usar("lista", &fresco).await.status, 401);

        // The person sees the agent in their list of tokens and disconnects it there...
        let otra = a.canjear(&a.aprobar("ver", &["ver"]).await, PRUEBA).await;
        let ultimo = dato(&otra, "access_token");
        let lista = cuentas.tokens(ana.id).await.unwrap();
        assert_eq!(lista.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["<b>Bot</b>"]);
        cuentas.delete_token(ana.id, lista[0].id).await.unwrap();
        assert_eq!(a.usar("lista", &ultimo).await.status, 401);
        assert_eq!(a.refrescar(&a.cliente, &dato(&otra, "refresh_token")).await.status, 400);

        // A token of the account enters too, without a browser...
        let yo = Identity { user: ana, abilities: vec!["ver".into()], generation: 0, token: String::new(), token_id: None };
        let propio = cuentas.create_token(&yo, "mi programa", &["ver".into()], None).await.unwrap();
        assert!(a.usar("lista", &propio.secret).await.text().contains("tres"));
    }
}

#[tokio::test]
async fn una_avalancha_de_registros_deja_solo_los_nuevos() {
    let db = Db::memory().await;
    migrate(&db, &[auth::migrations(), oauth::migrations()]).await.unwrap();
    let login = Login::new(&Accounts::new(&db, Rules::new(SITIO)), "Tienda", "/mcp", vec![]).sign_in("/acceso/entrar");
    let web = Web::new(App::new("Tienda").merge(login.site()));
    let mut a = Agente { web: &web, cliente: String::new(), galleta: String::new() };
    for _ in 0..510 {
        a.cliente = dato(&web.post("/oauth/registro").json(json!({"redirect_uris": [REGRESO]})).send().await, "client_id");
    }
    assert_eq!(sql!("SELECT count(*) FROM oauth_clients").scalar::<i64>(&db).await.unwrap(), 500);
    // The person signs in on the page of the application...
    let r = web.get(&format!("/oauth/autorizar?{}", a.solicitud("ver"))).send().await;
    assert!(r.header("location").starts_with("/acceso/entrar?volver=%2Foauth%2Fautorizar%3Fresponse_type%3Dcode%26client_id"));
}

#[tokio::test]
async fn un_agente_entra_sin_pedir_permisos() {
    let db = Db::memory().await;
    migrate(&db, &[auth::migrations(), oauth::migrations()]).await.unwrap();
    let cuentas = Accounts::new(&db, Rules::new(SITIO).role("dueño", &["ver", "borrar"]));
    let login = Login::new(&cuentas, "Tienda", "/mcp", vec![Scope::new("borrar", "Borrar tus cosas").only_if_asked()]);
    let web = Web::new(App::new("Tienda").merge(login.site()).merge(Mcp::new("Tienda", Cosas.tools().add(Yo), login).origin(SITIO).at("/mcp")));
    let ana = cuentas.create("ana@uno.example", "Ana", "dueño", "una clave larga", false).await.unwrap();
    let cliente = dato(&web.post("/oauth/registro").json(json!({"redirect_uris": [REGRESO]})).send().await, "client_id");
    let a = Agente { web: &web, cliente, galleta: format!("__Host-sesion={}", cuentas.open_session(ana.id).await.unwrap()) };

    let dado = a.canjear(&a.aprobar("", &[]).await, PRUEBA).await;
    assert!(dado.status == 200 && !dado.text().contains("scope"));
    let acceso = dato(&dado, "access_token");
    assert!(a.usar("quien", &acceso).await.text().contains("por Ana"));
    let falta = a.usar("borrar", &acceso).await;
    assert!(falta.status == 403 && falta.header("www-authenticate").contains(r#"error="insufficient_scope""#));

    // Asking only for something unknown is still an error, and so is approving nothing of what was asked...
    let r = web.get(&format!("/oauth/autorizar?{}", a.solicitud("volar"))).header("cookie", &a.galleta).send().await;
    assert!(r.header("location").contains("error=invalid_scope"));
    let q = a.solicitud("borrar");
    let r = a.formulario("/oauth/autorizar", &[("decision", "aprobar"), ("solicitud", &q)]).send().await;
    assert!(r.header("location").contains("error=access_denied"));
}
