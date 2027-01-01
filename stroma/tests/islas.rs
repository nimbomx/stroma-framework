//! Las islas: qué escribe la página, y qué archivos salen.

use std::fs;
use std::path::PathBuf;

use stroma::App;
use stroma::islands::{Islands, When};
use stroma::maud::html;
use stroma::serde_json::json;
use stroma::testing::Web;

/// Lo que deja `vite build` con dos islas que comparten Solid.
fn construido(n: &str) -> PathBuf {
    let c = std::env::temp_dir().join(format!("stroma-islas-{n}-{}", std::process::id()));
    fs::create_dir_all(&c).unwrap();
    let manifiesto = json!({
        "_parte.js": { "file": "parte-1.js", "name": "parte", "css": ["parte-1.css"] },
        "island:Agregar.jsx.js": { "file": "Agregar-1.js", "name": "Agregar", "isEntry": true, "imports": ["_parte.js"] },
        "island:Carrito.jsx.js": { "file": "Carrito-1.js", "name": "Carrito", "isEntry": true, "imports": ["_parte.js"], "css": ["Carrito-1.css"] },
    });
    for (f, texto) in [
        ("Agregar-1.js", "agregar"),
        ("Agregar-1.js.gz", "chico"),
        ("Carrito-1.js", "carrito"),
        ("Carrito-1.css", "a{}"),
        ("parte-1.js", "parte"),
        ("parte-1.css", "b{}"),
    ] {
        fs::write(c.join(f), texto).unwrap();
    }
    fs::write(c.join("manifest.json"), manifiesto.to_string()).unwrap();
    c
}

#[test]
fn la_pagina_pide_solo_lo_de_su_isla() {
    let islas = Islands::open(construido("pagina"));
    assert_eq!(islas.names(), ["Agregar", "Carrito"]);

    let datos = json!({ "nombre": "\"><script>alert(1)</script>" });
    let t = islas.show("Carrito", &datos, When::Load, html! { p { "Vacío" } }).into_string();
    for parte in [
        r#"<link rel="stylesheet" href="/islas/Carrito-1.css">"#,
        r#"<link rel="stylesheet" href="/islas/parte-1.css">"#,
        r#"<link rel="modulepreload" href="/islas/parte-1.js">"#,
        r#"<script type="module" src="/islas/islas.js"></script>"#,
        r#"data-src="/islas/Carrito-1.js" data-when="load""#,
        "<p>Vacío</p></stroma-island>",
    ] {
        assert!(t.contains(parte), "falta {parte} en {t}");
    }
    assert!(!t.contains("Agregar") && !t.contains("<script>alert"), "{t}");

    // La que espera no adelanta nada...
    let t = islas.show("Agregar", &(), When::default(), html! {}).into_string();
    assert!(t.contains(r#"data-when="visible""#) && !t.contains("modulepreload"), "{t}");
    assert!(islas.clone().at("/partes/").show("Agregar", &(), When::Idle, html! {}).into_string().contains(r#"data-src="/partes/Agregar-1.js""#));
}

#[test]
fn sin_construir_queda_lo_del_servidor() {
    let islas = Islands::open("/no/existe");
    assert!(islas.names().is_empty());
    assert_eq!(islas.show("Carrito", &(), When::Load, html! { p { "Vacío" } }).into_string(), "<p>Vacío</p>");
}

#[tokio::test]
async fn los_archivos_salen_comprimidos_y_no_se_vuelven_a_pedir() {
    let c = construido("archivos");
    fs::write(c.parent().unwrap().join("secreto.js"), "secreto").unwrap();
    let web = Web::new(App::new("Prueba").mount("/islas", Islands::open(c)));

    let r = web.get("/islas/Agregar-1.js").send().await;
    assert_eq!((r.status, r.text().as_str()), (200, "agregar"));
    assert!(r.header("cache-control").contains("immutable") && r.header("content-type").starts_with("text/javascript"));
    let r = web.get("/islas/Agregar-1.js").header("accept-encoding", "gzip, br").send().await;
    assert_eq!((r.header("content-encoding"), r.text().as_str()), ("gzip", "chico"));
    assert!(web.get("/islas/Carrito-1.css").send().await.header("content-type").starts_with("text/css"));
    assert!(web.get("/islas/islas.js").send().await.text().contains("stroma-island"));
    for no in ["/islas/manifest.json", "/islas/Agregar-1.js.gz", "/islas/otra.js", "/islas/..%2Fsecreto.js"] {
        assert_eq!(web.get(no).send().await.status, 404, "{no}");
    }
}

#[test]
fn en_desarrollo_se_ve_lo_recien_construido() {
    let c = construido("otra-vez");
    let islas = Islands::open(&c);
    let nuevo = json!({ "island:Mapa.jsx.js": { "file": "Mapa-1.js", "name": "Mapa", "isEntry": true } });
    fs::write(c.join("manifest.json"), nuevo.to_string()).unwrap();
    // Dos escrituras pueden caer en el mismo instante del reloj del disco.
    fs::File::open(c.join("manifest.json")).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(islas.names(), ["Mapa"]);
}
