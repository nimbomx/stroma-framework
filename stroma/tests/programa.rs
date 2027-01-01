//! The program with a real port: sockets, and stopping without cutting anything.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use stroma::Program;
use stroma::auth::{self, Accounts, Identity, Rules, Screens};
use stroma::axum::response::Response;
use stroma::db::migrate;
use stroma::events::Bus;
use stroma::prelude::*;
use stroma::program::{Stop, answer};
use stroma::testing::{Web, databases};
use stroma::ws::{Client, Gateway, Hub, Limits, Upgrade};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Barrier;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

struct Sala {
    bus: Bus,
}
impl Gateway for Sala {
    type Data = String;
    async fn opened(&self, c: &Client<String>) {
        c.join("sala");
        c.send(format!("hola {}", c.data));
    }
    async fn message(&self, c: &Client<String>, text: String) {
        match text.as_str() {
            "adios" => c.close(),
            "salgo" => {
                c.leave("sala");
                c.send("fuera");
            }
            t => self.bus.publish("sala", &format!("{}: {t}", c.data)).await.unwrap(),
        }
    }
}

struct Api {
    hub: Hub,
    sala: Arc<Sala>,
    barrier: Option<Arc<(Barrier, AtomicUsize)>>,
}
/// Sala
#[api]
impl Api {
    #[get("/sala/{nombre}")]
    async fn entra(&self, #[extract] up: Upgrade, nombre: String) -> Response {
        let response = self.hub.accept(up, "http://sitio.test", self.sala.clone(), nombre);
        if let Some(barrier) = &self.barrier
            && barrier.1.fetch_add(1, Ordering::Relaxed) < 2
        {
            barrier.0.wait().await;
        }
        response
    }
    #[get("/quien")]
    async fn quien(&self, #[extract] a: stroma::address::Address) -> String {
        format!("eres {}", a.0)
    }
    #[post("/guarda")]
    async fn guarda(&self, #[extract] todo: stroma::axum::body::Bytes) -> String {
        todo.len().to_string()
    }
    #[get("/lento")]
    async fn lento(&self) -> String {
        tokio::time::sleep(Duration::from_millis(300)).await;
        "listo".into()
    }
    #[get("/panico")]
    async fn panico(&self) -> String {
        panic!("a propósito")
    }
}

async fn arranca(limits: Limits) -> (std::net::SocketAddr, Stop, tokio::task::JoinHandle<()>) {
    let bus = Bus::memory();
    let hub = Hub::new(&bus, limits);
    let app = App::new("Sala").mount("/", Api { hub: hub.clone(), sala: Arc::new(Sala { bus }), barrier: None });
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (a, stop) = (l.local_addr().unwrap(), Stop::new());
    let s = stop.clone();
    let corre = tokio::spawn(async move {
        tokio::join!(answer(l, app, s.clone()), hub.run(s));
    });
    (a, stop, corre)
}

#[tokio::test]
async fn dos_handshakes_no_superan_un_cupo() {
    let bus = Bus::memory();
    let hub = Hub::new(&bus, Limits { clients: 1, ..Limits::default() });
    let barrier = Arc::new((Barrier::new(2), AtomicUsize::new(0)));
    let app = App::new("Sala").mount("/", Api { hub: hub.clone(), sala: Arc::new(Sala { bus }), barrier: Some(barrier) });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (address, stop) = (listener.local_addr().unwrap(), Stop::new());
    let (running_hub, running_stop) = (hub.clone(), stop.clone());
    let running = tokio::spawn(async move {
        tokio::join!(answer(listener, app, running_stop.clone()), running_hub.run(running_stop));
    });

    let (first, second) = tokio::join!(
        tokio_tungstenite::connect_async(format!("ws://{address}/sala/ana")),
        tokio_tungstenite::connect_async(format!("ws://{address}/sala/beto")),
    );
    assert_eq!(usize::from(first.is_ok()) + usize::from(second.is_ok()), 1);
    for result in [&first, &second] {
        if let Err(tokio_tungstenite::tungstenite::Error::Http(response)) = result {
            assert_eq!(response.status(), 503);
        }
    }
    let connection = first.ok().or_else(|| second.ok()).unwrap().0;
    tokio::time::timeout(Duration::from_secs(3), async {
        while hub.clients() != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    drop(connection);
    let replacement = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            match tokio_tungstenite::connect_async(format!("ws://{address}/sala/caro")).await {
                Ok((socket, _)) => break socket,
                Err(tokio_tungstenite::tungstenite::Error::Http(response)) if response.status() == 503 => tokio::task::yield_now().await,
                Err(error) => panic!("segunda conexión: {error}"),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(hub.clients(), 1);
    drop(replacement);
    stop.cancel();
    tokio::time::timeout(Duration::from_secs(5), running).await.unwrap().unwrap();
}

#[tokio::test]
async fn cero_cupos_rechaza_handshake() {
    let (address, stop, running) = arranca(Limits { clients: 0, ..Limits::default() }).await;
    let result = tokio_tungstenite::connect_async(format!("ws://{address}/sala/ana")).await;
    assert!(matches!(result, Err(tokio_tungstenite::tungstenite::Error::Http(response)) if response.status() == 503));
    stop.cancel();
    tokio::time::timeout(Duration::from_secs(5), running).await.unwrap().unwrap();
}

#[tokio::test]
async fn una_sala_en_vivo() {
    let (a, stop, corre) = arranca(Limits { message: 100, ..Limits::default() }).await;
    let entra = async |n: &str| tokio_tungstenite::connect_async(format!("ws://{a}/sala/{n}")).await.unwrap().0;
    let texto = |m: Option<Result<Message, _>>| m.unwrap().unwrap().into_text().unwrap().to_string();
    let (mut ana, mut beto) = (entra("ana").await, entra("beto").await);
    assert_eq!((texto(ana.next().await), texto(beto.next().await)), ("hola ana".into(), "hola beto".into()));
    ana.send("que tal".into()).await.unwrap();
    assert_eq!((texto(ana.next().await), texto(beto.next().await)), ("ana: que tal".into(), "ana: que tal".into()));
    beto.send("salgo".into()).await.unwrap();
    assert_eq!(texto(beto.next().await), "fuera");
    ana.send("sola".into()).await.unwrap();
    assert_eq!(texto(ana.next().await), "ana: sola");
    beto.send("adios".into()).await.unwrap();
    // The one who left the room heard nothing in between...
    assert!(matches!(beto.next().await, Some(Ok(Message::Close(Some(f)))) if u16::from(f.code) == 1000));

    let mut caro = entra("caro").await;
    caro.next().await;
    caro.send("x".repeat(500).into()).await.unwrap();
    assert!(matches!(caro.next().await, Some(Ok(Message::Close(Some(f)))) if u16::from(f.code) == 1009));

    let mut malo = format!("ws://{a}/sala/x").into_client_request().unwrap();
    malo.headers_mut().insert("origin", "http://malo.test".parse().unwrap());
    assert!(tokio_tungstenite::connect_async(malo).await.is_err());

    stop.cancel();
    assert!(matches!(ana.next().await, Some(Ok(Message::Close(Some(f)))) if u16::from(f.code) == 1001));
    tokio::time::timeout(Duration::from_secs(5), corre).await.unwrap().unwrap();
}

#[tokio::test]
async fn apagar_no_corta_una_peticion() {
    let (a, stop, corre) = arranca(Limits::default()).await;
    let pide = async |ruta: &str| {
        let mut s = TcpStream::connect(a).await.unwrap();
        s.write_all(format!("GET {ruta} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
        let mut t = String::new();
        s.read_to_string(&mut t).await.unwrap();
        t
    };
    let r = pide("/panico").await;
    assert!(r.starts_with("HTTP/1.1 503") && !r.contains("a propósito"), "{r}");
    assert!(pide("/quien").await.ends_with("eres 127.0.0.1"));
    let (r, ()) = tokio::join!(pide("/lento"), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        stop.cancel();
    });
    assert!(r.ends_with("listo"), "{r}");
    tokio::time::timeout(Duration::from_secs(5), corre).await.unwrap().unwrap();
    assert!(TcpStream::connect(a).await.is_err());
}

struct Privada {
    hub: Hub,
    sala: Arc<Sala>,
}
/// Privada
#[api(guard = Identity)]
impl Privada {
    #[get("/vivo")]
    async fn vivo(&self, #[extract] up: Upgrade, yo: Identity) -> Response {
        self.hub.accept(up, "http://sitio.test", self.sala.clone(), yo.user.name)
    }
}

#[tokio::test]
async fn quien_pierde_el_acceso_sale_de_lo_que_tenia_abierto() {
    for db in databases("vivo_acceso").await {
        migrate(&db, &[auth::migrations()]).await.unwrap();
        let cuentas =
            Accounts::new(&db, Rules::new("http://sitio.test").role("jefa", &["ver", "borrar"]).role("cliente", &["ver"]).also("http://*.sitio.test"));
        let (bus, ping) = (Bus::memory(), Duration::from_millis(60));
        let hub = Hub::new(&bus, Limits { ping, ..Limits::default() });
        let sala = Arc::new(Sala { bus });
        let paginas = Screens::new(&cuentas, "Sitio").door();
        let app = App::new("Sala")
            .mount("/api", Privada { hub: hub.clone(), sala: sala.clone() }.guard(cuentas.door()))
            .mount("/paginas", Privada { hub: hub.clone(), sala }.guard(paginas));
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (a, stop) = (l.local_addr().unwrap(), Stop::new());
        let (s, h) = (stop.clone(), hub.clone());
        let corre = tokio::spawn(async move { tokio::join!(answer(l, app, s.clone()), h.run(s)) });

        let entra = async |ruta: &str, nombre: &'static str, valor: String| {
            let mut r = format!("ws://{a}/{ruta}/vivo").into_client_request().unwrap();
            r.headers_mut().insert(nombre, valor.parse().unwrap());
            let mut w = tokio_tungstenite::connect_async(r).await.unwrap().0;
            assert!(w.next().await.unwrap().unwrap().is_text());
            w
        };
        // It answers the pings and hands over the code of the goodbye...
        let oye = |mut w: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>| {
            tokio::spawn(async move {
                loop {
                    match w.next().await {
                        Some(Ok(Message::Close(Some(f)))) => return u16::from(f.code),
                        Some(Ok(_)) => {}
                        otro => panic!("{otro:?}"),
                    }
                }
            })
        };
        let sale = async |t: tokio::task::JoinHandle<u16>| tokio::time::timeout(Duration::from_secs(5), t).await.unwrap().unwrap();
        let sesion = |k: &str| format!("sesion={k}");

        let ana = cuentas.create("ana@uno.example", "Ana", "jefa", "una clave larga", false).await.unwrap();
        let beto = cuentas.create("beto@uno.example", "Beto", "cliente", "una clave larga", false).await.unwrap();
        let (k1, k2) = (cuentas.open_session(ana.id).await.unwrap(), cuentas.open_session(ana.id).await.unwrap());
        let quieto = oye(entra("api", "cookie", sesion(&cuentas.open_session(beto.id).await.unwrap())).await);
        let (una, otra) = (oye(entra("api", "cookie", sesion(&k1)).await), oye(entra("paginas", "cookie", sesion(&k2)).await));
        let yo = cuentas.session(&k1).await.unwrap().unwrap();
        let t = cuentas.create_token(&yo, "programa", &["ver".into()], None).await.unwrap();
        let programa = oye(entra("api", "authorization", format!("Bearer {}", t.secret)).await);

        // A page of a subdomain opens its own connection, and not one of its neighbour...
        for (origen, host, entra) in [("uno", "uno", true), ("uno", "dos", false), ("malo", "malo.test", false)] {
            let mut r = format!("ws://{a}/api/vivo").into_client_request().unwrap();
            let host = if host.contains('.') { host.to_string() } else { format!("{host}.sitio.test") };
            let origen = if origen == "malo" { "http://malo.test".to_string() } else { format!("http://{origen}.sitio.test") };
            for (nombre, valor) in [("cookie", sesion(&k2)), ("origin", origen), ("host", host)] {
                r.headers_mut().insert(nombre, valor.parse().unwrap());
            }
            assert_eq!(tokio_tungstenite::connect_async(r).await.is_ok(), entra);
        }

        // Each one leaves for its own reason, and the others stay...
        cuentas.sign_out(&k1).await.unwrap();
        assert_eq!(sale(una).await, 1008);
        tokio::time::sleep(ping * 4).await;
        assert!(!otra.is_finished() && !programa.is_finished());
        cuentas.delete_token(ana.id, t.id).await.unwrap();
        assert_eq!(sale(programa).await, 1008);
        cuentas.update(ana.id, "cliente", true, None).await.unwrap();
        assert_eq!(sale(otra).await, 1008);
        let nueva = oye(entra("paginas", "cookie", sesion(&k2)).await);
        cuentas.change_password(&ana, "una clave larga", "otra clave larga").await.unwrap();
        assert_eq!(sale(nueva).await, 1008);

        assert!(!quieto.is_finished());
        stop.cancel();
        assert_eq!(sale(quieto).await, 1001);
        tokio::time::timeout(Duration::from_secs(5), corre).await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn solo_se_comprime_lo_que_no_guarda_un_secreto() {
    use axum::http::header::CACHE_CONTROL;
    use axum::response::IntoResponse;
    use axum::routing::get;
    use stroma::compress::Compress;

    let largo = "hola ".repeat(1000);
    let app = |which: Option<Compress>| {
        let (a, b, c, d) = (largo.clone(), largo.clone(), largo.clone(), largo.clone());
        let rutas = axum::Router::new()
            .route("/datos", get(move || async move { axum::Json(a) }))
            .route("/estilo", get(move || async move { ([(CACHE_CONTROL, "public, max-age=60")], b) }))
            .route("/entrar", get(move || async move { ([(CACHE_CONTROL, "no-store")], c) }))
            .route("/avisos", get(move || async move { ([("content-type", "text/event-stream")], d).into_response() }))
            .route("/corto", get(|| async { "hola" }));
        let app = App::new("Prueba").merge(rutas);
        Web::new(match which {
            Some(w) => app.compress(w),
            None => app,
        })
    };
    let pide = |web: Web, ruta: &'static str, quien: (&'static str, &'static str)| async move {
        let r = web.get(ruta).header("accept-encoding", "gzip, br").header(quien.0, quien.1).send().await;
        assert_eq!(r.status, 200);
        if r.header("content-encoding") == "gzip" {
            assert!(r.body.starts_with(&[0x1f, 0x8b]) && r.body.len() < 500 && r.header("vary").contains("accept-encoding"));
            return true;
        }
        false
    };
    let nadie = ("x-nadie", "1");
    let (galleta, token) = (("cookie", "__Host-sesion=a"), ("authorization", "Bearer a"));
    for (ruta, quien, safe, all) in [
        ("/datos", nadie, true, true),
        ("/datos", galleta, false, true),
        ("/datos", token, false, true),
        ("/estilo", galleta, true, true),
        ("/entrar", nadie, false, true),
        ("/avisos", nadie, false, false),
        ("/corto", nadie, false, false),
    ] {
        assert_eq!(pide(app(None), ruta, quien).await, safe, "{ruta} {quien:?}");
        assert_eq!(pide(app(Some(Compress::All)), ruta, quien).await, all, "{ruta} {quien:?}");
        assert!(!pide(app(Some(Compress::Off)), ruta, quien).await);
    }
    let r = app(None).get("/datos").send().await;
    assert!(r.header("content-encoding").is_empty() && r.body.len() > 5000);
}

#[tokio::test]
async fn quien_manda_de_mas_siempre_recibe_su_respuesta() {
    let (a, stop, tarea) = arranca(Limits::default()).await;
    for (largo, dice) in [(3_000_000, "413"), (500_000, "200"), (3_000_000, "413")] {
        let mut s = TcpStream::connect(a).await.unwrap();
        s.write_all(format!("POST /guarda HTTP/1.1\r\nhost: x\r\ncontent-length: {largo}\r\n\r\n").as_bytes()).await.unwrap();
        // Like a proxy: it sends everything before it looks at the answer...
        for _ in 0..largo / 100_000 {
            s.write_all(&[b'a'; 100_000]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let mut r = [0; 12];
        s.read_exact(&mut r).await.unwrap();
        assert_eq!(std::str::from_utf8(&r).unwrap(), format!("HTTP/1.1 {dice}"));
    }
    stop.cancel();
    tarea.await.unwrap();
}

#[tokio::test]
async fn el_navegador_recuerda_https_solo_si_llego_asi() {
    let web = |app: App| Web::new(app.health(|| async { None }));
    let dice = |web: Web, host: &'static str, proto: &'static str| async move {
        web.get("/up").header("host", host).header("x-forwarded-proto", proto).send().await.header("strict-transport-security").to_string()
    };
    let detras = || App::new("Prueba").proxies(1);
    assert_eq!(dice(web(detras()), "sitio.test", "https").await, "max-age=15552000");
    assert_eq!(dice(web(detras()), "sitio.test", "http").await, "");
    assert_eq!(dice(web(detras()), "localhost:8080", "https").await, "");
    assert_eq!(dice(web(App::new("Prueba")), "sitio.test", "https").await, "");
    assert_eq!(dice(web(detras().remember_https(Duration::ZERO)), "sitio.test", "https").await, "");
}

#[tokio::test]
async fn una_prueba_abre_un_websocket_sin_puerto() {
    let bus = Bus::memory();
    let hub = Hub::new(&bus, Limits::default());
    let stop = Stop::new();
    let oye = tokio::spawn(hub.clone().run(stop.clone()));
    let web = Web::new(App::new("prueba").mount("/", Api { hub, sala: Arc::new(Sala { bus }), barrier: None }));
    let entra = |origen: &str| web.get("/sala/ana").header("origin", origen).socket();
    let mut ana = entra("http://sitio.test").await.unwrap();
    assert_eq!(ana.next().await.as_deref(), Some("hola ana"));
    ana.send("ya").await;
    assert_eq!(ana.next().await.as_deref(), Some("ana: ya"));
    ana.send("adios").await;
    assert_eq!(ana.next().await, None);
    assert_eq!(entra("http://otro.test").await.err().unwrap().status, 403);
    assert_eq!(web.get("/nada").socket().await.err().unwrap().status, 404);
    drop(ana);
    stop.cancel();
    oye.await.unwrap();
}

#[tokio::test]
async fn una_persona_ve_la_falla_como_pagina_y_un_programa_como_json() {
    struct Falla;
    /// Falla
    #[api]
    impl Falla {
        #[get("/llena")]
        async fn llena(&self) -> Result<String, Problem> {
            Err(Problem::too_many(7))
        }
        #[get("/propia")]
        async fn propia(&self) -> Response {
            stroma::http::text(404, "ya la dibujé".into())
        }
    }
    let app = App::new("prueba")
        .mount("/", Falla)
        .error_page(|p| ([("content-security-policy", "default-src 'none'")], stroma::maud::html! { h1 { (p.status) } p { (p.detail) } }));
    let web = Web::new(app);
    let abre = |ruta: &str| web.get(ruta).header("accept", "text/html,application/xhtml+xml,*/*;q=0.8").header("accept-encoding", "gzip");

    let r = abre("/llena").header("accept-encoding", "identity").send().await;
    assert_eq!((r.status, r.header("retry-after"), r.header("content-type")), (429, "7", "text/html; charset=utf-8"));
    assert!(r.text().contains("Espera 7 segundos."));
    assert!(r.text().starts_with("<h1>429</h1>") && r.header("content-security-policy") == "default-src 'none'" && r.header("cache-control") == "no-store");
    // Also when the JSON left compressed...
    let r = abre("/llena").send().await;
    assert!(r.text().starts_with("<h1>429</h1>") && r.header("content-encoding").is_empty());
    let r = abre("/no-hay").send().await;
    assert!(r.status == 404 && r.text().contains("bien escrita"));
    assert_eq!(abre("/propia").header("accept-encoding", "identity").send().await.text(), "ya la dibujé");

    let r = web.get("/llena").header("accept", "*/*").send().await;
    assert_eq!((r.status, r.header("content-type")), (429, "application/problem+json"));
}

#[tokio::test]
async fn sin_pagina_propia_la_404_es_la_de_stroma() {
    let web = Web::new(App::new("prueba"));
    let r = web.get("/%3Cscript%3E").header("accept", "text/html").send().await;
    assert_eq!((r.status, r.header("content-type"), r.header("cache-control")), (404, "text/html; charset=utf-8", "no-store"));
    let page = r.text();
    assert!(page.contains("Hecho con Stroma") && !page.contains("<script>") && !page.contains(env!("CARGO_PKG_VERSION")));
    assert_eq!(stroma::page::review(&page), Vec::<String>::new());
    // A program gets the JSON of any other error...
    let r = web.get("/nada").send().await;
    assert_eq!((r.status, r.header("content-type")), (404, "application/problem+json"));
    assert!(r.text().contains("bien escrita"));
}

#[tokio::test]
async fn el_programa_dice_que_parte_se_detuvo() {
    let e = Program::new().named("los trabajos", |_| async {}).run().await.unwrap_err();
    assert_eq!(e.to_string(), "una parte del programa se detuvo: los trabajos terminó antes de tiempo");

    // One that does not listen to `stop` is cut when its time ends...
    let p = Program::new().grace(Duration::from_millis(50)).named("la que no oye", |_| std::future::pending());
    let stop = p.stop();
    stop.cancel();
    tokio::time::timeout(Duration::from_secs(3), p.run()).await.unwrap().unwrap();
}

#[tokio::test]
async fn el_limite_por_direccion_dice_cuanto_esperar() {
    let limites = stroma::address::PerAddress::new(&stroma::cache::Cache::memory()).all(1, 600);
    let web = Web::new(App::new("prueba").per_address(limites));
    let pide = async |acepta: &str| web.get("/nada").from("9.9.9.9").header("accept", acepta).send().await;
    assert_eq!(pide("*/*").await.status, 404);
    for (acepta, tipo) in [("text/html", "text/html; charset=utf-8"), ("*/*", "application/problem+json")] {
        let r = pide(acepta).await;
        assert_eq!((r.status, r.header("retry-after"), r.header("content-type")), (429, "600", tipo));
        assert!(r.text().contains("Espera 10 minutos."), "{}", r.text());
    }
}
