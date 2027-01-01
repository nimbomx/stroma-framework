//! Cache, events and broadcasts.

use std::sync::Arc;
use std::time::Duration;

use stroma::cache::{self, Cache};
use stroma::db::{Clock, Migrations, migrate};
use stroma::events::{Bus, Events, Message};
use stroma::prelude::*;
use stroma::testing::databases;

async fn recorrido(c: Cache, pasa: impl AsyncFn(i64)) {
    c.put("a", "1", 2).await.unwrap();
    assert_eq!(c.get("a").await.unwrap().as_deref(), Some("1"));
    assert!(!c.add("a", "2", 2).await.unwrap());
    pasa(3).await;
    assert_eq!(c.get("a").await.unwrap(), None);
    assert!(c.add("a", "2", 100).await.unwrap());
    c.forget("a").await.unwrap();
    assert_eq!(c.get("a").await.unwrap(), None);
    // The seconds of a counter start the first time, and do not start again...
    assert!(c.allow("ip", 2, 2).await.unwrap() && c.allow("ip", 2, 2).await.unwrap());
    assert!(!c.allow("ip", 2, 2).await.unwrap());
    assert_eq!(c.limit("ip", 2, 2).await.unwrap_err().status, 429);
    pasa(3).await;
    assert!(c.allow("ip", 2, 2).await.unwrap());
    let caro = async |n: i64| c.remember::<i64, Problem, _>("caro", 60, || async move { Ok(n) }).await.unwrap();
    assert_eq!((caro(1).await, caro(2).await), (1, 1));
}

#[tokio::test]
async fn la_cache_en_cada_casa() {
    let reloj = Clock::fixed(1_000);
    recorrido(Cache::memory_with(reloj.clone()), async |s| reloj.advance(s)).await;
    for db in databases("cache").await {
        let reloj = Clock::fixed(1_000);
        let db = db.with_clock(reloj.clone());
        migrate(&db, &[cache::migrations()]).await.unwrap();
        recorrido(Cache::sql(&db), async |s| reloj.advance(s)).await;
    }
    #[cfg(feature = "redis")]
    if let Ok(url) = std::env::var("STROMA_PRUEBAS_REDIS") {
        let r = stroma::redis::Redis::open(&url, &format!("cache{}", std::process::id())).await.unwrap();
        recorrido(Cache::redis(&r), async |s| tokio::time::sleep(Duration::from_secs(s as u64)).await).await;
    }
}

#[tokio::test]
async fn una_cache_caida_no_detiene_la_pagina() {
    // Its table does not exist...
    let c = Cache::sql(&Db::memory().await);
    assert_eq!(c.remember::<i64, Problem, _>("x", 1, || async { Ok(7) }).await.unwrap(), 7);
}

struct Vendido {
    cuantos: i64,
}

#[tokio::test]
async fn un_oyente_que_falla_deshace_todo() {
    let db = Db::memory().await;
    migrate(&db, &[Migrations::new("x").step("x", "CREATE TABLE ventas (n {int} NOT NULL)")]).await.unwrap();
    let eventos = Events::new()
        .on(|e: Arc<Vendido>, tx| async move { Ok(sql!("INSERT INTO ventas VALUES ({e.cuantos})").exec(&tx).await.map(drop)?) })
        .on(|e: Arc<Vendido>, _| async move { if e.cuantos > 5 { Err(Problem::new(409, "no hay tantos")) } else { Ok(()) } });
    for n in [3, 9] {
        let ev = eventos.clone();
        let r = db.tx(|tx| async move { ev.emit(&tx, Vendido { cuantos: n }).await }).await;
        assert_eq!(r.is_ok(), n == 3);
    }
    assert_eq!(sql!("SELECT n FROM ventas").scalars::<i64>(&db).await.unwrap(), [3]);
}

async fn se_oye(uno: Bus, otro: Bus) {
    let mut oido = otro.listen();
    // The ear may still be opening...
    let m = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            uno.publish("sala", "hola").await.unwrap();
            if let Ok(Ok(m)) = tokio::time::timeout(Duration::from_millis(100), oido.recv()).await {
                return m;
            }
        }
    });
    assert_eq!(m.await.unwrap(), Message { channel: "sala".into(), text: "hola".into() });
    assert!(uno.publish("sala", &"x".repeat(9000)).await.is_err());
}

#[tokio::test]
async fn un_aviso_llega_a_quien_comparte_el_bus() {
    let b = Bus::memory();
    se_oye(b.clone(), b).await;
}

#[tokio::test]
async fn un_aviso_cruza_por_postgres_y_por_redis() {
    for db in databases("avisos").await.into_iter().skip(1) {
        let (uno, otro) = (Bus::sql(&db), Bus::sql(&db));
        se_oye(uno.clone(), otro.clone()).await;
        // In a transaction that fails, it never leaves...
        let mut oido = otro.listen();
        let u = uno.clone();
        let _: Result<(), Problem> = db
            .tx(|tx| async move {
                u.within(&tx).publish("sala", "nunca").await?;
                Err(Problem::new(400, ""))
            })
            .await;
        uno.publish("sala", "fin").await.unwrap();
        while let Ok(m) = oido.recv().await {
            assert_ne!(m.text, "nunca");
            if m.text == "fin" {
                break;
            }
        }
    }
    #[cfg(feature = "redis")]
    if let Ok(url) = std::env::var("STROMA_PRUEBAS_REDIS") {
        let r = stroma::redis::Redis::open(&url, "avisos").await.unwrap();
        se_oye(Bus::redis(&r), Bus::redis(&r)).await;
    }
}
