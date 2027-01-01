//! El programa completo en memoria, con SQLite en lugar de PostgreSQL.

use plantilla::{app, reglas, tablas};
use stroma::auth::Accounts;
use stroma::db::migrate;
use stroma::page::review;
use stroma::prelude::*;
use stroma::serde_json::json;
use stroma::testing::Web;

const SITIO: &str = "http://sitio.test";

/// Una cuenta y la galleta de su sesión.
async fn sesion(cuentas: &Accounts, correo: &str) -> String {
    let u = cuentas.create(correo, "Prueba", "miembro", "una frase larga", false).await.unwrap();
    let llave = cuentas.open_session(u.id).await.unwrap();
    cuentas.cookie(&llave).split(';').next().unwrap().to_string()
}

/// Agrega aquí cada página nueva. Lo que `review` encuentra se explica en `reglas/base/`.
#[stroma::tokio::test(crate = "stroma::tokio")]
async fn a_ninguna_pagina_le_falta_nada() {
    let db = Db::memory().await;
    let web = Web::new(app(&db, &Accounts::new(&db, reglas(SITIO))));
    for ruta in ["/"] {
        let r = web.get(ruta).send().await;
        assert_eq!((r.status, review(&r.text())), (200, vec![]), "{ruta}");
    }
    assert!(web.get("/robots.txt").send().await.text().contains("Sitemap: http://sitio.test/sitemap.xml"));
    assert!(web.get("/sitemap.xml").send().await.text().contains("<loc>http://sitio.test/</loc>"));
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn una_persona_escribe_notas_y_nadie_mas_las_ve() {
    let db = Db::memory().await;
    migrate(&db, &tablas()).await.unwrap();
    let cuentas = Accounts::new(&db, reglas(SITIO));
    let web = Web::new(app(&db, &cuentas));
    assert_eq!(web.get("/up").send().await.status, 200);
    assert_eq!(web.get("/notas").send().await.status, 401);

    let (ana, beto) = (sesion(&cuentas, "ana@sitio.test").await, sesion(&cuentas, "beto@sitio.test").await);
    let pide = |metodo: &str, ruta: &str, quien: &str| web.call(metodo, ruta).header("cookie", quien).header("origin", SITIO);
    assert_eq!(pide("POST", "/notas", &ana).json(json!({"texto": "Comprar pan"})).send().await.status, 201);
    assert_eq!(pide("POST", "/notas", &ana).json(json!({"texto": ""})).send().await.status, 422);
    assert_eq!(pide("DELETE", "/notas/1", &beto).send().await.status, 404);
    assert_eq!(pide("DELETE", "/notas/1", &ana).send().await.status, 204);

    // El inicio dice quién entró, y lo que no existe es una página para una persona y JSON para un programa.
    assert!(pide("GET", "/", &ana).send().await.text().contains("Entraste como <strong>Prueba</strong>"));
    let r = web.get("/no-hay").header("accept", "text/html").send().await;
    assert_eq!((r.status, review(&r.text())), (404, vec![]));
}
