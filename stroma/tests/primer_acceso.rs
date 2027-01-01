//! The first account of an installation: who may create it, only once, and what happens before and after.

use serde_json::json;
use stroma::auth::{self, ACCOUNTS, Accounts, Api, Fault, First, Rules, Screens, Setup};
use stroma::command::Secret;
use stroma::db::migrate;
use stroma::prelude::*;
use stroma::testing::{Answer, Web, databases};

const SITIO: &str = "http://localhost:8080";
const TOKEN: &str = "un-token-largo-y-al-azar";
const ANA: [(&str, &str); 3] = [("nombre", "Ana"), ("correo", "ana@uno.example"), ("clave", "una frase larga")];

fn cuentas(db: &Db, quien: First) -> Accounts {
    let reglas = Rules::new(SITIO).role("desarrollador", &[ACCOUNTS]).role("miembro", &[]).sign_up("miembro");
    Accounts::new(db, reglas).first_access("desarrollador", quien)
}
fn web(c: &Accounts) -> Web {
    let pantallas = Screens::new(c, "Prueba").accounts();
    Web::new(App::new("Prueba").setup(Setup::new(c, "Prueba").home("/dentro")).mount("/cuenta", Api::new(c)).mount("/acceso", pantallas))
}
fn con_token() -> First {
    First::Token(Secret::new(TOKEN))
}
async fn envia(web: &Web, token: &str, desde: &str) -> Answer {
    let mut forma = ANA.to_vec();
    forma.push(("token", token));
    web.post("/setup").header("origin", SITIO).from(desde).form(&forma).send().await
}
async fn abre(web: &Web, ruta: &str) -> Answer {
    web.get(ruta).header("accept", "text/html,*/*").send().await
}

#[tokio::test]
async fn con_token_se_crea_una_sola_vez_y_despues_no_existe() {
    for db in databases("primer_acceso").await {
        migrate(&db, &[auth::migrations()]).await.unwrap();
        let c = cuentas(&db, con_token());
        let w = web(&c);

        // While it is missing, every page leads here, and a program gets its usual answer...
        for ruta in ["/", "/acceso/entrar", "/lo-que-sea"] {
            let r = abre(&w, ruta).await;
            assert_eq!((r.status, r.header("location"), r.header("cache-control")), (303, "/setup", "no-store"), "{ruta}");
        }
        assert_eq!(w.get("/lo-que-sea").send().await.status, 404);
        assert_eq!(abre(&w, "/setup/estilos.css").await.status, 200);
        let pagina = abre(&w, "/setup").await;
        assert!(pagina.status == 200 && pagina.text().contains("name=\"token\"") && !pagina.text().contains(TOKEN));

        // Nobody signs up before the first one...
        let alta = json!({"nombre": "Eva", "correo": "eva@uno.example", "clave": "una frase larga"});
        assert_eq!(w.post("/cuenta/registro").header("origin", SITIO).json(alta).send().await.status, 409);
        assert_eq!(w.post("/acceso/registro").header("origin", SITIO).form(&ANA).send().await.status, 409);

        assert_eq!(envia(&w, "otro", "9.9.9.9").await.status, 401);
        assert_eq!(envia(&w, "", "9.9.9.9").await.status, 401);
        let ajeno = w.post("/setup").header("origin", "https://malo.test").form(&[("token", TOKEN)]).send().await;
        assert_eq!(ajeno.status, 403);
        let mal = w.post("/setup").header("origin", SITIO).form(&[("token", TOKEN), ("nombre", "Ana"), ("correo", "ana@uno.example"), ("clave", "corta")]);
        assert_eq!(mal.send().await.status, 422);
        assert!(c.pending().await.unwrap() && c.users().await.unwrap().is_empty());

        let hecha = envia(&w, TOKEN, "9.9.9.9").await;
        assert_eq!((hecha.status, hecha.header("location")), (303, "/dentro"));
        let galleta = hecha.header("set-cookie").split(';').next().unwrap().to_string();
        assert_eq!(c.users().await.unwrap()[0].0.role, "desarrollador");

        // It closed, for this copy and for one that starts now...
        for w in [&w, &web(&cuentas(&db, con_token())), &web(&cuentas(&db, First::Anyone))] {
            assert_eq!((abre(w, "/setup").await.status, envia(w, TOKEN, "9.9.9.9").await.status), (404, 404));
            assert!(w.get("/setup").header("accept", "text/html").send().await.text().contains("Hecho con Stroma"));
            assert_eq!(abre(w, "/acceso/entrar").await.status, 200);
            // Nothing tells it apart from an address that never existed...
            for metodo in ["GET", "HEAD", "POST", "PUT", "DELETE", "OPTIONS"] {
                for acepta in ["*/*", "text/html"] {
                    let pide = async |ruta: &str| {
                        let r = w.call(metodo, ruta).header("accept", acepta).header("accept-encoding", "gzip").bytes("text/plain", "{").send().await;
                        let mut h = r.headers.clone();
                        // The server writes the length and drops the body of a HEAD, and here there is no server...
                        h.remove("content-length");
                        (r.status, h, if metodo == "HEAD" { String::new() } else { r.text() })
                    };
                    let nada = pide("/nada").await;
                    assert_eq!(nada.0, 404);
                    for ruta in ["/setup", "/setup/", "/setup/estilos.css", "/setup/nada"] {
                        assert_eq!(pide(ruta).await, nada, "{metodo} {acepta} {ruta}");
                    }
                }
            }
        }
        assert!(matches!(c.create_first("b@uno.example", "Beto", "una frase larga").await, Err(Fault::AlreadySetUp)));

        // And who came first creates the others, with a password that is seen once.
        let crea = |rol: &str, g: &str| {
            let forma = [("nombre", "Beto"), ("correo", "beto@uno.example"), ("rol", rol)];
            w.post("/acceso/cuentas").header("origin", SITIO).header("cookie", g).form(&forma).send()
        };
        assert_eq!(crea("jefe", &galleta).await.status, 422);
        let r = crea("miembro", &galleta).await;
        let clave = r.text().split("<code>").nth(1).unwrap().split('<').next().unwrap().to_string();
        assert!(r.status == 201 && clave.len() == 20 && r.header("cache-control").contains("no-store"));
        assert!(!w.get("/acceso/cuentas").header("cookie", &galleta).send().await.text().contains(&clave));
        let beto = c.users().await.unwrap().into_iter().find(|u| u.0.email == "beto@uno.example").unwrap().0;
        assert!(beto.temporary && beto.role == "miembro");
        c.set_password(beto.id, "una frase larga", false, None).await.unwrap();
        let suya = c.cookie(&c.open_session(beto.id).await.unwrap());
        assert_eq!(crea("desarrollador", suya.split(';').next().unwrap()).await.status, 403);
        assert_eq!(w.get("/acceso/cuentas").send().await.status, 303);

        // Deleting everybody does not open it again...
        sql!("DELETE FROM auth_sessions").exec(&db).await.unwrap();
        sql!("DELETE FROM auth_users").exec(&db).await.unwrap();
        assert_eq!(envia(&web(&cuentas(&db, First::Anyone)), "", "9.9.9.9").await.status, 404);
    }
}

#[tokio::test]
async fn dos_a_la_vez_no_crean_dos() {
    for db in databases("primer_acceso_dos").await {
        migrate(&db, &[auth::migrations()]).await.unwrap();
        // Each one is another copy of the program...
        let copias: Vec<Web> = (0..6).map(|_| web(&cuentas(&db, First::Anyone))).collect();
        let hechas =
            futures_util::future::join_all(copias.iter().enumerate().map(|(i, w)| {
                let correo = format!("p{i}@uno.example");
                async move {
                    w.post("/setup").header("origin", SITIO).form(&[("nombre", "P"), ("correo", &correo), ("clave", "una frase larga")]).send().await.status
                }
            }))
            .await;
        assert_eq!((hechas.iter().filter(|s| **s == 303).count(), hechas.iter().filter(|s| **s == 404).count()), (1, 5), "{hechas:?}");
        assert_eq!(cuentas(&db, First::Closed).users().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn abierto_solo_sirve_en_esta_maquina_y_sin_token_dice_que_falta() {
    let db = Db::memory().await;
    migrate(&db, &[auth::migrations()]).await.unwrap();
    let w = web(&cuentas(&db, First::Local));
    assert_eq!(abre(&w, "/setup").await.status, 200);
    let pide = || w.get("/setup").header("accept", "text/html");
    assert_eq!(pide().from("192.168.1.9").send().await.status, 403);
    assert_eq!(pide().header("host", "malo.test").send().await.status, 403);
    assert_eq!(pide().header("x-forwarded-for", "127.0.0.1").send().await.status, 403);
    assert_eq!(pide().header("host", "[::1]:8080").from("::1").send().await.status, 200);
    assert_eq!(envia(&w, "", "192.168.1.9").await.status, 403);
    let fuera = Accounts::new(&db, Rules::new("https://tienda.example").role("desarrollador", &[])).first_access("desarrollador", First::Local);
    assert_eq!(abre(&web(&fuera), "/setup").await.status, 403);

    let w = web(&cuentas(&db, First::Closed));
    let r = abre(&w, "/setup").await;
    assert!(r.status == 403 && r.text().contains("TOKEN_INICIO") && !r.text().contains("<form"));
    assert_eq!(envia(&w, "", "127.0.0.1").await.status, 403);

    // Trying tokens stops, and only for who tries...
    let w = web(&cuentas(&db, con_token()));
    for _ in 0..10 {
        assert_eq!(envia(&w, "adivino", "8.8.8.8").await.status, 401);
    }
    assert_eq!(envia(&w, TOKEN, "8.8.8.8").await.status, 429);
    assert_eq!(envia(&w, TOKEN, "9.9.9.9").await.status, 303);
}

#[tokio::test]
async fn una_instalacion_con_cuentas_nunca_se_abre() {
    for db in databases("primer_acceso_antes").await {
        migrate(&db, &[auth::migrations()]).await.unwrap();
        // As a database that comes from before this page...
        sql!("INSERT INTO auth_users (email, name, role, password, temporary, created_at) VALUES ('a@uno.example', 'A', 'miembro', 'x', false, 7)")
            .exec(&db)
            .await
            .unwrap();
        sql!("DROP TABLE auth_setup").exec(&db).await.unwrap();
        sql!("DELETE FROM stroma_migrations WHERE name = 'first_account'").exec(&db).await.unwrap();
        migrate(&db, &[auth::migrations()]).await.unwrap();
        assert_eq!(sql!("SELECT done_at FROM auth_setup").scalar::<i64>(&db).await.unwrap(), 7);
        assert_eq!(abre(&web(&cuentas(&db, First::Anyone)), "/setup").await.status, 404);
    }
    // An account from the terminal closes it too, and one that is undone does not...
    let db = Db::memory().await;
    migrate(&db, &[auth::migrations()]).await.unwrap();
    let c = cuentas(&db, First::Anyone);
    let r: Result<(), Fault> = db
        .tx(|tx| {
            let c = c.within(&tx);
            async move {
                c.create("a@uno.example", "A", "miembro", "una frase larga", false).await?;
                assert!(!c.pending().await?);
                Err(Fault::BadName)
            }
        })
        .await;
    assert!(r.is_err() && c.pending().await.unwrap());
    c.create("a@uno.example", "A", "miembro", "una frase larga", false).await.unwrap();
    assert!(!c.pending().await.unwrap());
}
