//! Accounts from sign-up to a lost password, through their API and their screens.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use stroma::auth::{self, Accounts, Api, Fault, Identity, NewToken, Rules, Screens, User};
use stroma::db::{Clock, migrate};
use stroma::prelude::*;
use stroma::testing::{Answer, Call, Web, databases};

const SITIO: &str = "https://tienda.test";

fn reglas() -> Rules {
    Rules::new(SITIO).role("dueño", &["ver", "borrar"]).role("cliente", &["ver"]).sign_up("cliente")
}

fn galleta(r: &Answer) -> String {
    r.header("set-cookie").split(';').next().unwrap().to_string()
}
fn cambio(c: Call) -> Call {
    c.header("origin", SITIO)
}

struct Notas;
/// Notas
#[api(guard = Identity)]
impl Notas {
    #[get("/")]
    async fn mias(&self, yo: Identity) -> String {
        yo.user.name
    }
    #[delete("/")]
    async fn borra(&self, yo: Identity) -> Result<(), Problem> {
        yo.authorize("borrar")
    }
}

#[tokio::test]
async fn sin_entrega_el_olvido_falla_para_todos_y_no_guarda_llaves() {
    for db in databases("cuentas_sin_entrega").await {
        migrate(&db, &[auth::migrations()]).await.unwrap();
        let cuentas = Accounts::new(&db, reglas());
        cuentas.create("ana@uno.example", "Ana", "cliente", "una clave larga", false).await.unwrap();
        let web = Web::new(App::new("Prueba").mount("/cuenta", Api::new(&cuentas)));
        for email in ["ana@uno.example", "nadie@uno.example"] {
            assert_eq!(web.post("/cuenta/olvide").json(json!({"correo": email})).send().await.status, 503);
        }
        let waiting: i64 = sql!("SELECT count(*) FROM auth_resets").scalar(&db).await.unwrap();
        assert_eq!(waiting, 0);
    }
}

#[tokio::test]
async fn del_registro_a_la_clave_perdida() {
    for db in databases("cuentas").await {
        let reloj = Clock::fixed(1_800_000_000);
        let db = db.with_clock(reloj.clone());
        migrate(&db, &[auth::migrations()]).await.unwrap();
        let buzon = Arc::new(Mutex::new(String::new()));
        let b = buzon.clone();
        let cuentas = Accounts::new(&db, reglas()).on_reset(move |_, k| {
            *b.lock().unwrap() = k;
            async {}
        });
        let web = Web::new(App::new("Prueba").mount("/cuenta", Api::new(&cuentas)).mount("/notas", Notas.guard(cuentas.door())));
        let post = |p: &str, c: &str, j: Value| cambio(web.post(&format!("/cuenta{p}"))).header("cookie", c).json(j).send();
        let yo = |c: String| web.get("/cuenta/yo").header("cookie", c).send();

        // Sign up opens a session, and the same email cannot come back...
        let alta = json!({"correo": " Ana@Uno.example ", "nombre": "Ana", "clave": "una clave larga"});
        let r = post("/registro", "", alta.clone()).await;
        assert_eq!(r.status, 201);
        assert!(r.header("set-cookie").contains("HttpOnly; SameSite=Lax; Secure"));
        let sesion = galleta(&r);
        assert_eq!(post("/registro", "", alta).await.status, 422);
        assert_eq!(post("/registro", "", json!({"correo": "b@uno.example", "nombre": "B", "clave": "corta"})).await.status, 422);
        assert_eq!(web.get("/cuenta/yo").send().await.status, 401);
        let ana: User = yo(sesion.clone()).await.json();
        assert_eq!((ana.email.as_str(), ana.role.as_str()), ("ana@uno.example", "cliente"));

        // A change from another site is refused, even with the cookie...
        let pide = json!({"nombre": "mi agente", "permisos": ["ver", "borrar"], "clave": "una clave larga", "dias": 0});
        let malo = web.post("/cuenta/tokens").header("origin", "https://malo.test").header("cookie", sesion.clone()).json(pide.clone()).send().await;
        assert_eq!(malo.status, 403);

        // Only a person who knows the current password may make a durable token...
        assert_eq!(post("/tokens", &sesion, json!({"nombre": "sin clave", "permisos": ["ver"], "dias": 0})).await.status, 422);
        assert_eq!(post("/tokens", &sesion, json!({"nombre": "clave mala", "permisos": ["ver"], "clave": "equivocada", "dias": 0})).await.status, 401);

        // A token never gets more than its person, and cannot make others...
        let t: NewToken = post("/tokens", &sesion, pide.clone()).await.json();
        let quien = cuentas.token(&t.secret).await.unwrap().unwrap();
        assert_eq!((quien.abilities.clone(), quien.token.as_str()), (vec!["ver".to_string()], "mi agente"));
        assert_eq!(cuentas.tokens(ana.id).await.unwrap()[0].expires_at, None);
        let portador = format!("Bearer {}", t.secret);
        assert_eq!(web.get("/notas").header("authorization", &portador).send().await.text(), "Ana");
        assert_eq!(web.call("DELETE", "/notas").header("authorization", &portador).send().await.status, 403);
        assert_eq!(web.post("/cuenta/tokens").header("authorization", &portador).json(pide.clone()).send().await.status, 403);
        assert!(!web.get("/cuenta/tokens").header("cookie", sesion.clone()).send().await.text().contains(&t.secret));
        let authenticated = cuentas.session(sesion.strip_prefix("__Host-sesion=").unwrap()).await.unwrap().unwrap();
        let blank = cuentas.create_token(&authenticated, "", &["ver".into()], None).await.unwrap();
        let bearer = format!("Bearer {}", blank.secret);
        assert_eq!(web.get("/cuenta/tokens").header("authorization", &bearer).send().await.status, 403);
        assert_eq!(web.call("DELETE", &format!("/cuenta/tokens/{}", t.id)).header("authorization", &bearer).send().await.status, 403);
        assert!(cuentas.token(&t.secret).await.unwrap().is_some());

        // A forgotten password: the key works once, and closes everything that was open...
        assert_eq!(post("/olvide", "", json!({"correo": "nadie@uno.example"})).await.status, 204);
        assert_eq!(*buzon.lock().unwrap(), "");
        assert_eq!(post("/olvide", "", json!({"correo": "ana@uno.example"})).await.status, 204);
        let nueva = json!({"llave": *buzon.lock().unwrap(), "nueva": "otra clave larga"});
        assert_eq!(post("/restablecer", "", nueva.clone()).await.status, 204);
        assert_eq!(post("/restablecer", "", nueva).await.status, 401);
        assert_eq!(yo(sesion).await.status, 401);
        assert_eq!(web.get("/cuenta/yo").header("authorization", &portador).send().await.status, 401);

        // Signing in and out...
        let entra = |clave: &str| post("/entrar", "", json!({"correo": "ana@uno.example", "clave": clave}));
        let (otra, tercera) = (galleta(&entra("otra clave larga").await), galleta(&entra("otra clave larga").await));
        let duradero: NewToken = post("/tokens", &otra, json!({"nombre": "otro", "permisos": ["ver"], "clave": "otra clave larga", "dias": 0})).await.json();
        let changed = post("/clave", &otra, json!({"actual": "otra clave larga", "nueva": "la tercera clave"})).await;
        assert_eq!(changed.status, 204);
        assert!(changed.header("set-cookie").contains("Max-Age=0"));
        assert_eq!((yo(otra.clone()).await.status, yo(tercera).await.status), (401, 401));
        assert_eq!(web.get("/cuenta/yo").header("authorization", format!("Bearer {}", duradero.secret)).send().await.status, 401);
        assert_eq!(post("/salir", &otra, json!({})).await.status, 204);
        assert_eq!(yo(otra).await.status, 401);

        // With a temporary password, only changing it is allowed...
        cuentas.create("eva@uno.example", "Eva", "cliente", "una clave prestada", true).await.unwrap();
        let eva = galleta(&post("/entrar", "", json!({"correo": "eva@uno.example", "clave": "una clave prestada"})).await);
        assert_eq!(web.get("/notas").header("cookie", eva.clone()).send().await.status, 403);
        assert_eq!(post("/tokens", &eva, pide.clone()).await.status, 403);
        assert_eq!(post("/clave", &eva, json!({"actual": "una clave prestada", "nueva": "una clave propia"})).await.status, 204);
        assert_eq!(yo(eva.clone()).await.status, 401);
        let eva = galleta(&post("/entrar", "", json!({"correo": "eva@uno.example", "clave": "una clave propia"})).await);
        assert_eq!(post("/tokens", &eva, json!({"nombre": "mi agente", "permisos": ["ver"], "clave": "una clave propia"})).await.status, 201);

        // The password counts as recent for a while, and only the right one renews it...
        let llave = eva.strip_prefix("__Host-sesion=").unwrap();
        let ella = cuentas.session(llave).await.unwrap().unwrap().user;
        assert!(cuentas.recent(llave, 900).await.unwrap());
        reloj.advance(901);
        assert!(!cuentas.recent(llave, 900).await.unwrap());
        assert!(matches!(cuentas.confirm(&ella, "otra cosa aqui", llave).await, Err(Fault::WrongPassword)));
        cuentas.confirm(&ella, "una clave propia", llave).await.unwrap();
        assert!(cuentas.recent(llave, 900).await.unwrap());

        // The last account with a role keeps it...
        let jefa = cuentas.create("jefa@uno.example", "Jefa", "dueño", "una clave de jefa", false).await.unwrap();
        assert!(matches!(cuentas.update(jefa.id, "cliente", true, Some("dueño")).await, Err(Fault::LastOne { .. })));
        assert!(matches!(cuentas.update(jefa.id, "dueño", false, Some("dueño")).await, Err(Fault::LastOne { .. })));
        cuentas.update(ella.id, "dueño", true, Some("dueño")).await.unwrap();
        cuentas.update(jefa.id, "cliente", true, Some("dueño")).await.unwrap();
        assert!(matches!(cuentas.update(999, "cliente", true, None).await, Err(Fault::NotFound)));

        // An account that is off cannot come in, and five failures make the sixth wait...
        cuentas.update(ana.id, "cliente", false, None).await.unwrap();
        assert_eq!(entra("la tercera clave").await.status, 401);
        cuentas.update(ana.id, "cliente", true, None).await.unwrap();
        for _ in 0..4 {
            assert_eq!(entra("mala").await.status, 401);
        }
        assert_eq!(entra("la tercera clave").await.status, 429);
        reloj.advance(901);
        let s = galleta(&entra("la tercera clave").await);
        reloj.advance(14 * 86_400);
        assert_eq!(yo(s).await.status, 401);
    }
}

#[tokio::test]
async fn las_pantallas_llevan_a_donde_ibas() {
    let db = Db::memory().await;
    migrate(&db, &[auth::migrations()]).await.unwrap();
    let cuentas = Accounts::new(&db, reglas());
    let p = Screens::new(&cuentas, "La <Tienda>");
    assert_eq!(p.reset_link("a&b"), "https://tienda.test/acceso/restablecer?llave=a%26b");
    let web = Web::new(App::new("Prueba").mount("/panel", Notas.guard(p.door())).mount("/acceso", p));

    let r = web.get("/panel?a=1").send().await;
    assert_eq!((r.status, r.header("location")), (303, "/acceso/entrar?volver=%2Fpanel%3Fa%3D1"));
    let r = web.get(r.header("location")).send().await;
    assert!(r.text().contains("La &lt;Tienda&gt;") && r.text().contains(r#"name="volver" value="/panel?a=1""#));
    assert!(r.header("content-security-policy").contains("frame-ancestors 'none'"));
    assert!(web.get("/acceso/estilos.css").send().await.text().contains("--accent: light-dark(#dc2626, #dc2626)"));

    let datos = [("correo", "ana@uno.example"), ("nombre", "Ana"), ("clave", "una clave larga"), ("volver", "https://malo.test")];
    assert_eq!(web.post("/acceso/registro").header("origin", "https://malo.test").form(&datos).send().await.status, 403);
    let r = cambio(web.post("/acceso/registro")).form(&datos).send().await;
    assert_eq!((r.status, r.header("location")), (303, "/"));
    let s = galleta(&r);
    assert_eq!(web.get("/panel").header("cookie", s.clone()).send().await.text(), "Ana");
    // A token may hold less than its person, so it does not open pages...
    let ana = cuentas.session(s.split_once('=').unwrap().1).await.unwrap().unwrap();
    let t = cuentas.create_token(&ana, "", &[], None).await.unwrap().secret;
    assert_eq!(web.get("/panel").header("authorization", format!("Bearer {t}")).send().await.status, 403);
    let r = cambio(web.post("/acceso/entrar")).form(&[("correo", "ana@uno.example"), ("clave", "mala")]).send().await;
    assert!(r.status == 401 && r.text().contains("no son correctos"));
    let r = cambio(web.post("/acceso/salir")).header("cookie", s.clone()).send().await;
    assert!(r.header("set-cookie").contains("Max-Age=0"));
    assert_eq!(web.get("/panel").header("cookie", s).send().await.status, 303);
    let _ = stroma::http::local_path("/", "/");
}

#[tokio::test]
async fn cada_subdominio_tiene_sus_sesiones_y_no_toca_a_otro() {
    let db = Db::memory().await;
    migrate(&db, &[auth::migrations()]).await.unwrap();
    let web = |r: Rules| Web::new(App::new("Prueba").mount("/cuenta", Api::new(&Accounts::new(&db, r))));
    let varias = web(reglas().also("https://*.tienda.test/").also_if(|o| o == "https://barberia.example"));
    let entra = async |w: &Web, origen: &str, host: &str| {
        let r = w.post("/cuenta/entrar").header("origin", origen).header("host", host);
        r.json(json!({"correo": "ana@uno.example", "clave": "una clave larga"})).send().await.status
    };
    Accounts::new(&db, reglas()).create("ana@uno.example", "Ana", "cliente", "una clave larga", false).await.unwrap();

    // Without asking for it, only the public address...
    assert_eq!(entra(&web(reglas()), "https://uno.tienda.test", "uno.tienda.test").await, 403);
    for (origen, host, espera) in [
        (SITIO, "tienda.test", 200),
        ("https://uno.tienda.test", "uno.tienda.test", 200),
        ("https://uno.tienda.test", "UNO.tienda.test", 200),
        ("https://barberia.example", "barberia.example", 200),
        // One business against another, http, a deeper name, one that only looks like it, and one that nobody declared.
        ("https://uno.tienda.test", "dos.tienda.test", 403),
        ("https://uno.tienda.test", "tienda.test", 403),
        ("http://uno.tienda.test", "uno.tienda.test", 403),
        ("https://a.b.tienda.test", "a.b.tienda.test", 403),
        ("https://malatienda.test", "malatienda.test", 403),
        ("https://.tienda.test", ".tienda.test", 403),
        ("https://uno.tienda.test:8443", "uno.tienda.test:8443", 403),
        ("https://malo.test", "malo.test", 403),
        ("null", "null", 403),
    ] {
        assert_eq!(entra(&varias, origen, host).await, espera, "{origen} en {host}");
    }
    for mala in ["https://*", "https://*.mx", "*.tienda.test", "https://*.*.tienda.test", ""] {
        assert!(std::panic::catch_unwind(|| reglas().also(mala)).is_err(), "{mala}");
    }
    // The cookie stays in the address that gave it.
    let c = Accounts::new(&db, reglas().also("https://*.tienda.test"));
    assert!(c.cookie("x").starts_with("__Host-sesion=x; Path=/;") && !c.cookie("x").contains("Domain"));
}

#[tokio::test]
async fn una_invitacion_dura_lo_que_dices() {
    for db in databases("cuentas_invita").await {
        let reloj = Clock::fixed(1_800_000_000);
        let db = db.with_clock(reloj.clone());
        migrate(&db, &[auth::migrations()]).await.unwrap();
        let cuentas = Accounts::new(&db, reglas());
        let (ana, llave) = cuentas.invite("ana@uno.example", "Ana", "miembro", 7 * 86_400).await.unwrap();
        reloj.advance(7 * 86_400 - 1);
        cuentas.reset_password(&llave, "la que yo quise").await.unwrap();
        assert!(cuentas.sign_in("ana@uno.example", "la que yo quise").await.is_ok());
        assert!(cuentas.reset_password(&llave, "otra vez la uso").await.is_err());

        // It ended, and the person is invited again...
        let (beto, vieja) = cuentas.invite("beto@uno.example", "Beto", "miembro", 60).await.unwrap();
        reloj.advance(60);
        assert!(cuentas.reset_password(&vieja, "la clave de beto").await.is_err());
        let nueva = cuentas.password_key(beto.id, 60).await.unwrap();
        cuentas.reset_password(&nueva, "la clave de beto").await.unwrap();
        assert!(cuentas.password_key(ana.id + 99, 60).await.is_err());

        // Who is still missing, and the last key turns off the others...
        let (caro, primera) = cuentas.invite("caro@uno.example", "Caro", "miembro", 60).await.unwrap();
        let t = db.now();
        let falta = cuentas.invited().await.unwrap();
        assert_eq!((falta.len(), &falta[0].user, falta[0].at, falta[0].until), (1, &caro, t, Some(t + 60)));
        let segunda = cuentas.password_key(caro.id, 600).await.unwrap();
        assert!(cuentas.reset_password(&primera, "la clave de caro").await.is_err());
        assert_eq!(cuentas.invited().await.unwrap()[0].until, Some(t + 600));

        // Its page says where the person is going...
        let pantallas = Screens::new(&cuentas, "Citas").welcome(|u| async move { format!("{}, Café Luna te invitó a su agenda.", u.name) });
        let web = Web::new(App::new("Citas").mount("/acceso", pantallas));
        let hoja = |llave: &str| web.get(&format!("/acceso/restablecer?llave={llave}")).send();
        assert!(hoja(&segunda).await.text().contains("Caro, Café Luna te invitó a su agenda."));
        assert_eq!(hoja(&primera).await.status, 401);
        let de_ana = cuentas.password_key(ana.id, 60).await.unwrap();
        let r = hoja(&de_ana).await;
        assert!(r.status == 200 && !r.text().contains("invitó"));

        reloj.advance(600);
        assert_eq!(cuentas.invited().await.unwrap()[0].until, None);
        let ultima = cuentas.password_key(caro.id, 60).await.unwrap();
        cuentas.reset_password(&ultima, "la clave de caro").await.unwrap();
        assert!(cuentas.invited().await.unwrap().is_empty());
    }
}

#[cfg(feature = "bcrypt")]
#[tokio::test]
async fn una_contrasena_de_bcrypt_se_cambia_al_entrar() {
    for db in databases("cuentas_bcrypt").await {
        migrate(&db, &[auth::migrations()]).await.unwrap();
        let c = Accounts::new(&db, reglas());
        let vieja = "$2y$07$BCryptRequires22Chrcte/VlQH0piJtjXl.0t1XkA8pw9dMXTpOq";
        let ana = c.import(" Ana@uno.example ", "Ana", "cliente", vieja).await.unwrap();
        let guardada = async || sql!("SELECT password FROM auth_users WHERE id = {ana.id}").scalar::<String>(&db).await.unwrap();

        assert!(matches!(c.sign_in("ana@uno.example", "otra").await, Err(Fault::WrongPassword)));
        assert!(matches!(c.sign_in("nadie@uno.example", "rasmuslerdorf").await, Err(Fault::WrongPassword)));
        assert_eq!(guardada().await, vieja);
        // The session that it opens survives the change...
        let llave = c.sign_in("ana@uno.example", "rasmuslerdorf").await.unwrap();
        assert!(guardada().await.starts_with("$argon2id$") && c.session(&llave).await.unwrap().is_some());
        assert!(c.sign_in("ana@uno.example", "rasmuslerdorf").await.is_ok());

        // What already is Argon2 comes in as it is, and what nobody can read, or would take minutes, does not...
        let suya = guardada().await;
        c.import("beto@uno.example", "Beto", "cliente", &suya).await.unwrap();
        assert!(c.sign_in("beto@uno.example", "rasmuslerdorf").await.is_ok());
        let caras = [vieja.replace("$07$", "$31$"), suya.replace("m=19456", "m=4194304"), suya.replace("t=2", "t=999")];
        for no in ["", "rasmuslerdorf", "5f4dcc3b5aa765d61d8327deb882cf99", "$2y$07$corta"].into_iter().chain(caras.iter().map(String::as_str)) {
            assert!(matches!(c.import("caro@uno.example", "Caro", "cliente", no).await, Err(Fault::BadHash)), "{no}");
        }
        assert!(matches!(c.import("ana@uno.example", "Ana", "cliente", vieja).await, Err(Fault::EmailTaken)));
    }
}

#[test]
#[should_panic(expected = "Clock::fixed")]
fn el_reloj_de_verdad_no_se_adelanta() {
    Clock::default().advance(60);
}

/// Prints how long a wrong password takes. Run it by hand, with `--release` and `--ignored --nocapture`.
#[cfg(feature = "bcrypt")]
#[ignore = "mide tiempos"]
#[tokio::test]
async fn el_tiempo_no_dice_que_correos_existen() {
    let db = Db::memory().await;
    migrate(&db, &[auth::migrations()]).await.unwrap();
    let c = Accounts::new(&db, reglas());
    c.import("vieja@uno.example", "Ana", "cliente", "$2y$12$4Umg0rCJwMswRw/l.SwHvuQV01coP0eWmGzd61QH2RvAOMANUBGC.").await.unwrap();
    c.create("nueva@uno.example", "Beto", "cliente", "una frase larga", false).await.unwrap();
    for correo in ["vieja@uno.example", "nueva@uno.example", "nadie@uno.example"] {
        for _ in 0..4 {
            let t = std::time::Instant::now();
            assert!(c.sign_in(correo, "no es esta").await.is_err());
            println!("{correo}: {:?}", t.elapsed());
        }
    }
}

#[tokio::test]
async fn quien_administra_cambia_papeles_y_apaga_cuentas() {
    for db in databases("cuentas_papeles").await {
        migrate(&db, &[auth::migrations()]).await.unwrap();
        let c = Accounts::new(&db, Rules::new(SITIO).role("jefe", &[auth::ACCOUNTS]).role("miembro", &[]));
        let web = Web::new(App::new("Tienda").mount("/acceso", Screens::new(&c, "Tienda").accounts()));
        let nueva = async |correo: &str, papel: &str| c.create(correo, correo, papel, "una frase larga", false).await.unwrap().id;
        let (ana, beto, caro) = (nueva("ana@uno.example", "jefe").await, nueva("beto@uno.example", "jefe").await, nueva("caro@uno.example", "miembro").await);
        let llave = async |id: i64| c.cookie(&c.open_session(id).await.unwrap()).split(';').next().unwrap().to_string();
        let (de_ana, de_beto, de_caro) = (llave(ana).await, llave(beto).await, llave(caro).await);
        let cambia = async |galleta: &str, id: i64, papel: &str, activa: bool| {
            let id = id.to_string();
            let mut forma = vec![("id", id.as_str()), ("rol", papel)];
            forma.extend(activa.then_some(("activa", "si")));
            cambio(web.post("/acceso/cuentas/cambiar")).header("cookie", galleta).form(&forma).send().await.status
        };
        let pagina = web.get("/acceso/cuentas").header("cookie", &de_ana).send().await.text();
        assert!(pagina.contains("Cambiar a caro@uno.example") && !pagina.contains("Cambiar a ana@uno.example"));
        assert_eq!(stroma::page::review(&pagina), Vec::<String>::new());

        assert_eq!(cambia(&de_caro, caro, "jefe", true).await, 403);
        assert_eq!(cambia(&de_ana, caro, "dios", true).await, 422);
        assert_eq!(cambia(&de_ana, ana, "miembro", true).await, 422);
        assert_eq!(cambia(&de_ana, 999, "jefe", true).await, 404);
        let ajena = web.post("/acceso/cuentas/cambiar").header("origin", "https://malo.test").header("cookie", &de_ana);
        assert_eq!(ajena.form(&[("id", "3"), ("rol", "jefe")]).send().await.status, 403);

        assert_eq!(cambia(&de_ana, caro, "jefe", true).await, 200);
        assert_eq!(c.find(" CARO@uno.example ").await.unwrap().unwrap().role, "jefe");
        assert_eq!(cambia(&de_ana, caro, "jefe", false).await, 200);
        assert!(c.find("caro@uno.example").await.unwrap().is_none());
        assert_ne!(web.get("/acceso/cuentas").header("cookie", &de_caro).send().await.status, 200);
        // Ana and Beto at the same time: one of them stays...
        let (a, b) = tokio::join!(cambia(&de_ana, beto, "miembro", true), cambia(&de_beto, ana, "miembro", true));
        assert!((a == 200) != (b == 200), "{a} {b}");
        let jefes = c.users().await.unwrap().into_iter().filter(|(u, activa)| *activa && u.role == "jefe").count();
        assert_eq!(jefes, 1);
    }
}

#[tokio::test]
async fn una_cuenta_llega_con_su_numero_y_recibe_su_liga() {
    for db in databases("cuentas_numero").await {
        migrate(&db, &[auth::migrations()]).await.unwrap();
        let c = Accounts::new(&db, reglas());
        let suya = {
            c.create("semilla@uno.example", "Semilla", "cliente", "una frase larga", false).await.unwrap();
            sql!("SELECT password FROM auth_users").scalar::<String>(&db).await.unwrap()
        };
        for id in [40, 7] {
            let u = c.import_as(id, &format!("u{id}@uno.example"), "Ana", "cliente", &suya).await.unwrap();
            assert_eq!(u.id, id);
        }
        assert!(matches!(c.import_as(7, "otra@uno.example", "Otra", "cliente", &suya).await, Err(Fault::NumberTaken)));
        assert!(c.find("otra@uno.example").await.unwrap().is_none());
        assert!(c.create("nueva@uno.example", "Nueva", "cliente", "una frase larga", false).await.unwrap().id > 40);
        assert!(c.sign_in("u7@uno.example", "una frase larga").await.is_ok());

        let liga = |correo: &str| stroma::command::Users::Link { email: correo.into(), at: "/acceso".into() };
        liga("u7@uno.example").run(&c).await.unwrap();
        assert_eq!(sql!("SELECT user_id FROM auth_resets").scalars::<i64>(&db).await.unwrap(), [7]);
        assert!(liga("nadie@uno.example").run(&c).await.unwrap_err().to_string().contains("No hay una cuenta"));
    }
}
