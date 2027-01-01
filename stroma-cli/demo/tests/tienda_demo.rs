//! El programa completo, con SQLite en memoria y también con PostgreSQL si `STROMA_PRUEBAS_PG` dice dónde.

use stroma::cache::Cache;
use stroma::db::migrate;
use stroma::events::Bus;
use stroma::page::review;
use stroma::prelude::*;
use stroma::serde_json::{Value, json};
use stroma::testing::{Answer, Web, databases};
use tienda_demo::{Limpiar, Piezas, app, tablas, trabajador};

const SITIO: &str = "http://sitio.test";

async fn piezas(db: &Db) -> Piezas {
    migrate(db, &tablas()).await.unwrap();
    Piezas::new(db, SITIO, Cache::memory(), Bus::memory())
}

/// Salió bien y, si es una página, no le falta nada para quien usa un lector de pantalla, un buscador o un agente.
fn revisada(r: Answer, ruta: &str) -> Answer {
    assert_eq!(r.status, 200, "{ruta}");
    if r.header("content-type").starts_with("text/html") {
        assert_eq!(review(&r.text()), Vec::<String>::new(), "{ruta}");
    }
    r
}

/// Una cuenta y la galleta de su sesión.
async fn sesion(p: &Piezas, correo: &str) -> String {
    let u = p.cuentas.create(correo, "Ana <b>", "miembro", "una frase larga", false).await.unwrap();
    let llave = p.cuentas.open_session(u.id).await.unwrap();
    p.cuentas.cookie(&llave).split(';').next().unwrap().to_string()
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn comprar_cobrar_y_ver_solo_lo_propio() {
    for db in databases("demo").await {
        let p = piezas(&db).await;
        let web = Web::new(app(&p));
        for ruta in ["/", "/tienda", "/carga", "/up", "/api/salud", "/demo.js", "/demo.css", "/api.md", "/acceso/entrar", "/robots.txt", "/sitemap.xml"] {
            revisada(web.get(ruta).send().await, ruta);
        }
        let l: Value = web.get("/api/productos?pagina=2").send().await.json();
        assert_eq!((&l["pagina"], &l["productos"][0]["id"], &l["productos"][0]["nombre"]), (&json!(2), &json!(21), &json!("Producto <21>")));
        assert!(web.get("/tienda?pagina=2").send().await.text().contains("Producto &lt;21&gt;"));
        assert_eq!(web.get("/api/productos/99999").send().await.status, 404);

        // Sin entrar, las páginas privadas mandan a entrar...
        assert_eq!(web.get("/cuenta").send().await.header("location"), "/acceso/entrar");
        assert_eq!(web.get("/sala").send().await.header("location"), "/acceso/entrar?volver=%2Fsala");

        let (ana, beto) = (sesion(&p, "ana@sitio.test").await, sesion(&p, "beto@sitio.test").await);
        let compra = |quien: &str, origen: &str| {
            web.post("/cuenta/pedidos").header("cookie", quien).header("origin", origen).form(&[("producto_id", "3"), ("cantidad", "2")]).send()
        };
        assert_eq!(compra(&ana, SITIO).await.header("location"), "/cuenta");
        assert_ne!(compra(&ana, "http://malo.test").await.header("location"), "/cuenta");
        let cuenta = async |quien: &str| -> Answer { revisada(web.get("/cuenta").header("cookie", quien).send().await, "/cuenta") };
        let vista = cuenta(&ana).await.text();
        assert!(vista.contains("data-pedido=\"1\">nuevo") && !vista.contains("data-pedido=\"2\"") && vista.contains("Ana &lt;b&gt;"));
        assert!(!cuenta(&beto).await.text().contains("data-pedido=\""));

        // El aviso sale solo a quien pidió...
        let mut oido = p.avisos.listen();
        sql!("UPDATE stroma_jobs SET run_at = 0").exec(&db).await.unwrap();
        trabajador(&p).drain().await.unwrap();
        assert_eq!(oido.recv().await.unwrap().channel, "persona:1");
        assert!(cuenta(&ana).await.text().contains("data-pedido=\"1\">cobrado"));
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn la_api_valida_y_la_limpieza_deja_lo_nuevo() {
    let db = Db::memory().await;
    let p = piezas(&db).await;
    let web = Web::new(app(&p));
    let pide = |cantidad: i64| web.post("/api/pedidos").json(json!({"producto_id": 5, "cliente": "Ana", "cantidad": cantidad})).send();
    let r = pide(3).await;
    assert_eq!((r.status, r.text().as_str()), (201, r#"{"id":1,"producto_id":5,"cliente":"Ana","cantidad":3,"total":3555,"estado":"nuevo"}"#));
    assert_eq!(pide(0).await.status, 422);
    sql!("UPDATE pedidos SET creado = 5").exec(&db).await.unwrap();
    pide(1).await;
    stroma::queue::Queue::sql(&db).push(&Limpiar {}, Default::default()).await.unwrap();
    trabajador(&p).drain().await.unwrap();
    assert_eq!(sql!("SELECT id FROM pedidos").scalars::<i64>(&db).await.unwrap(), [2]);
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn un_agente_ve_productos_y_solo_pide_con_permiso() {
    let db = Db::memory().await;
    let p = piezas(&db).await;
    let web = Web::new(app(&p));
    let llamar = async |llave: &str, metodo: &str, datos: Value| {
        let r = web
            .post("/mcp")
            .header("host", "sitio.test")
            .header("accept", "application/json, text/event-stream")
            .header("authorization", format!("Bearer {llave}"));
        r.json(json!({"jsonrpc": "2.0", "id": 1, "method": metodo, "params": datos})).send().await
    };
    assert_eq!(llamar("nada", "tools/list", json!({})).await.status, 401);
    sesion(&p, "ana@sitio.test").await;
    let ana = p.cuentas.session(&p.cuentas.open_session(1).await.unwrap()).await.unwrap().unwrap();
    let sin_permisos = p.cuentas.create_token(&ana, "agente", &[], None).await.unwrap();
    let solo_ver = sin_permisos.secret;
    let puede = p.cuentas.create_token(&ana, "agente", &["pedidos:crear".into()], None).await.unwrap().secret;

    // Las páginas son para personas, así que un token no compra por ahí...
    for llave in [&solo_ver, &puede] {
        let r = web.post("/cuenta/pedidos").header("authorization", format!("Bearer {llave}")).form(&[("producto_id", "3"), ("cantidad", "1")]).send().await;
        assert_eq!(r.status, 403);
        let bearer = format!("Bearer {llave}");
        for path in ["/cuenta", "/cuenta/vivo", "/sala", "/sala/vivo"] {
            assert_eq!(web.get(path).header("authorization", &bearer).send().await.status, 403, "{path}");
        }
    }
    let bearer = format!("Bearer {solo_ver}");
    let revoke = format!("/cuenta/agentes/{}/desconectar", sin_permisos.id);
    assert_eq!(web.post(&revoke).header("authorization", &bearer).send().await.status, 403);
    assert!(p.cuentas.token(&solo_ver).await.unwrap().is_some());
    assert_eq!(sql!("SELECT count(*) FROM pedidos").scalar::<i64>(&db).await.unwrap(), 0);

    let ver = llamar(&solo_ver, "tools/call", json!({"name": "tienda_producto", "arguments": {"id": 7}})).await;
    assert!(ver.text().contains("Producto <7>"), "{}", ver.text());
    let pedir = json!({"name": "pedidos_crear", "arguments": {"producto_id": 7, "cantidad": 1}});
    assert_eq!(llamar(&solo_ver, "tools/call", pedir.clone()).await.status, 403);
    assert!(llamar(&puede, "tools/call", pedir).await.text().contains("nuevo"));
    let lista = json!({"name": "pedidos_lista", "arguments": {}});
    assert_eq!(llamar(&solo_ver, "tools/call", lista.clone()).await.status, 403);
    assert_eq!(llamar(&puede, "tools/call", lista.clone()).await.status, 403);
    let lector = p.cuentas.create_token(&ana, "lector", &["pedidos:leer".into()], None).await.unwrap().secret;
    assert!(llamar(&lector, "tools/call", lista).await.text().contains("nuevo"));
    assert_eq!(sql!("SELECT persona_id FROM pedidos").scalar::<i64>(&db).await.unwrap(), 1);
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn recuperar_clave_en_el_demo_requiere_modo_local_explicito() {
    for db in databases("demo_recuperacion").await {
        let p = piezas(&db).await;
        p.cuentas.create("ana@sitio.test", "Ana", "miembro", "una frase larga", false).await.unwrap();
        assert!(matches!(p.cuentas.forgot_password("ana@sitio.test").await, Err(stroma::auth::Fault::NoDelivery)));
        assert_eq!(sql!("SELECT count(*) FROM auth_resets").scalar::<i64>(&db).await.unwrap(), 0);
        let local = Piezas::new(&db, SITIO, Cache::memory(), Bus::memory()).recuperacion_local();
        local.cuentas.forgot_password("ana@sitio.test").await.unwrap();
        assert_eq!(sql!("SELECT count(*) FROM auth_resets").scalar::<i64>(&db).await.unwrap(), 1);
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn un_grant_oauth_para_comprar_no_puede_leer_pedidos() {
    let db = Db::memory().await;
    let p = piezas(&db).await;
    let cookie = sesion(&p, "ana@sitio.test").await;
    let web = Web::new(app(&p));
    let redirect = "http://localhost:9/cb";
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let registration = web.post("/oauth/registro").json(json!({"client_name": "Bot", "redirect_uris": [redirect]})).send().await;
    assert_eq!(registration.status, 201);
    let client_id = registration.json::<Value>()["client_id"].as_str().unwrap().to_string();
    let request = format!(
        "response_type=code&client_id={client_id}&redirect_uri={redirect}&state=x&code_challenge={challenge}&code_challenge_method=S256&resource={SITIO}/mcp&scope=pedidos:crear"
    );
    let decision = web
        .post("/oauth/autorizar")
        .header("origin", SITIO)
        .header("cookie", &cookie)
        .bytes("application/x-www-form-urlencoded", format!("solicitud={}&decision=aprobar&permiso=pedidos:crear", stroma::http::encode(&request)))
        .send()
        .await;
    assert_eq!(decision.status, 303, "{}", decision.text());
    let code = decision.header("location").split_once("code=").unwrap().1.split('&').next().unwrap();
    let exchange = web
        .post("/oauth/token")
        .bytes(
            "application/x-www-form-urlencoded",
            format!("grant_type=authorization_code&client_id={client_id}&code={code}&redirect_uri={redirect}&code_verifier={verifier}&resource={SITIO}/mcp"),
        )
        .send()
        .await;
    assert_eq!(exchange.status, 200, "{}", exchange.text());
    let access = exchange.json::<Value>()["access_token"].as_str().unwrap().to_string();
    let listing = web
        .post("/mcp")
        .header("accept", "application/json, text/event-stream")
        .header("authorization", format!("Bearer {access}"))
        .json(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "pedidos_lista", "arguments": {}}}))
        .send()
        .await;
    assert_eq!(listing.status, 403, "{}", listing.text());
}
