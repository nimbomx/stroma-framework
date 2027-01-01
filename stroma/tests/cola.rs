//! The same story of the jobs on SQLite, PostgreSQL and Redis.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use stroma::db::{Clock, Db, migrate};
use stroma::prelude::*;
use stroma::queue::{self, Counts, Failed, Options, Queue, Task, Worker};
use stroma::testing::databases;

#[data]
struct Saludo {
    nombre: String,
}
impl Task for Saludo {
    const KIND: &'static str = "saludo";
}
fn saludo(nombre: &str) -> Saludo {
    Saludo { nombre: nombre.into() }
}

type Buzon = Arc<Mutex<Vec<String>>>;

fn trabajador(q: &Queue, buzon: &Buzon) -> Worker {
    let buzon = buzon.clone();
    Worker::new(q.clone()).on(move |s: Saludo| {
        let buzon = buzon.clone();
        async move {
            match s.nombre.as_str() {
                "roto" => return Err(Failed::retry("sin red")),
                "panico" => panic!("a propósito"),
                n => buzon.lock().unwrap().push(format!("hola {n}")),
            }
            Ok(())
        }
    })
}

async fn recorrido(q: Queue) {
    let buzon = Buzon::default();
    let w = trabajador(&q, &buzon);
    let o = Options::default;
    q.push(&saludo("Ana"), Options { priority: 200, ..o() }).await.unwrap();
    q.push(&saludo("Beto"), o()).await.unwrap();
    q.push(&saludo("mañana"), Options { delay: 86_400, ..o() }).await.unwrap();
    assert!(q.push(&saludo("Uno"), Options { unique: "u".into(), priority: 300, ..o() }).await.unwrap());
    assert!(!q.push(&saludo("Uno"), Options { unique: "u".into(), ..o() }).await.unwrap());
    assert_eq!(w.drain().await.unwrap(), 3);
    assert_eq!(*buzon.lock().unwrap(), ["hola Beto", "hola Ana", "hola Uno"]);
    assert!(q.push(&saludo("Uno"), Options { unique: "u".into(), ..o() }).await.unwrap());
    assert_eq!(w.drain().await.unwrap(), 1);

    // A failure waits for its next attempt, and the last one stays as failed...
    q.push(&saludo("roto"), o()).await.unwrap();
    q.push(&saludo("panico"), Options { max_attempts: 1, ..o() }).await.unwrap();
    q.add("raro", "{}", &o()).await.unwrap();
    q.add("saludo", "no es json", &o()).await.unwrap();
    assert_eq!(w.drain().await.unwrap(), 4);
    assert_eq!(q.counts().await.unwrap(), Counts { waiting: 2, running: 0, failed: 3 });
    assert_eq!(q.retry_failed().await.unwrap(), 3);
    assert_eq!(q.counts().await.unwrap().failed, 0);
    w.drain().await.unwrap();

    // A job whose lease ended goes to another worker, and the first one can no longer close it...
    let cola = ["default".to_string()];
    q.push(&saludo("Caro"), o()).await.unwrap();
    let primero = q.take(&cola, 0).await.unwrap().unwrap();
    let segundo = q.take(&cola, 60).await.unwrap().unwrap();
    assert_eq!((primero.id, segundo.attempt), (segundo.id, 2));
    assert!(!q.renew(&primero, 60).await.unwrap());
    assert!(q.renew(&segundo, 60).await.unwrap());
    q.done(&primero).await.unwrap();
    assert_eq!(q.counts().await.unwrap().running, 1);
    q.done(&segundo).await.unwrap();
    assert_eq!(q.counts().await.unwrap().running, 0);

    // Neither can it after `retry_failed`, which counts the attempts again...
    q.push(&saludo("Dora"), Options { priority: 1, ..o() }).await.unwrap();
    let viejo = q.take(&cola, 0).await.unwrap().unwrap();
    let otro = q.take(&cola, 60).await.unwrap().unwrap();
    q.put_back(&otro, None, "no sirve").await.unwrap();
    assert!(q.retry_failed().await.unwrap() > 0);
    let nuevo = q.take(&cola, 60).await.unwrap().unwrap();
    assert_eq!((viejo.id, viejo.attempt), (nuevo.id, nuevo.attempt));
    q.done(&viejo).await.unwrap();
    q.put_back(&viejo, None, "tarde").await.unwrap();
    assert_eq!(q.counts().await.unwrap().running, 1);
    q.done(&nuevo).await.unwrap();
}

#[tokio::test]
async fn los_trabajos_corren_en_orden_y_sobreviven() {
    for db in databases("cola").await {
        migrate(&db, &[queue::migrations()]).await.unwrap();
        recorrido(Queue::sql(&db)).await;

        // A job added in a transaction that fails never existed...
        let antes = Queue::sql(&db).counts().await.unwrap();
        let r: Result<(), stroma::db::Error> = db
            .tx(|tx| async move {
                Queue::sql(&tx).push(&saludo("nadie"), Options::default()).await?;
                Err(stroma::db::Error::NotFound)
            })
            .await;
        assert!(r.is_err());
        assert_eq!(Queue::sql(&db).counts().await.unwrap(), antes);
    }
}

#[cfg(feature = "redis")]
#[tokio::test]
async fn lo_mismo_en_redis() {
    let Ok(url) = std::env::var("STROMA_PRUEBAS_REDIS") else { return };
    let r = stroma::redis::Redis::open(&url, &format!("prueba{}", std::process::id())).await.unwrap();
    recorrido(Queue::redis(&r)).await;
}

#[tokio::test]
async fn un_horario_agrega_una_vez_por_momento() {
    let reloj = Clock::fixed(1_000_000);
    let db = Db::memory().await.with_clock(reloj.clone());
    migrate(&db, &[queue::migrations()]).await.unwrap();
    let buzon = Buzon::default();
    let arma = || trabajador(&Queue::sql(&db), &buzon).every(&db, "saludo", "*/5 * * * *", &saludo("cron"), Options::default());
    let (uno, dos) = (arma(), arma());
    assert_eq!(uno.tick().await.unwrap(), 0);
    reloj.advance(3600);
    assert_eq!((uno.tick().await.unwrap(), dos.tick().await.unwrap()), (1, 0));
    assert_eq!(uno.drain().await.unwrap(), 1);
    assert_eq!(*buzon.lock().unwrap(), ["hola cron"]);
}

#[tokio::test]
async fn el_trabajador_despierta_y_termina_lo_que_empezo() {
    for db in databases("cola_viva").await {
        migrate(&db, &[queue::migrations()]).await.unwrap();
        let q = Queue::sql(&db);
        let hechos = Buzon::default();
        let h = hechos.clone();
        let w = Worker::new(q.clone()).on(move |s: Saludo| {
            let h = h.clone();
            async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                h.lock().unwrap().push(s.nombre);
                Ok(())
            }
        });
        let stop = stroma::program::Stop::new();
        let corre = tokio::spawn(w.run(stop.clone()));
        for i in 0..20 {
            q.push(&saludo(&i.to_string()), Options::default()).await.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        stop.cancel();
        corre.await.unwrap();
        let c = q.counts().await.unwrap();
        assert!(c.running == 0 && c.waiting < 20, "{c:?}");
        assert_eq!(hechos.lock().unwrap().len() as i64, 20 - c.waiting);
    }
}

/// Without a key, the job travels with whatever follows it in the transaction, and nobody can tell.
#[tokio::test]
async fn un_trabajo_que_viaja_con_el_final_no_se_pierde_ni_se_adelanta() {
    use stroma::db::Error;
    for db in databases("cola_final").await {
        migrate(&db, &[queue::migrations()]).await.unwrap();
        db.script("CREATE TABLE cosas (n INTEGER PRIMARY KEY)").await.unwrap();
        let hay = async |db: &Db| sql!("SELECT count(*) FROM stroma_jobs").scalar::<i64>(db).await.unwrap();

        // The only thing of the transaction, many, and one that is read right after...
        for veces in [1, 3, 20] {
            sql!("DELETE FROM stroma_jobs").exec(&db).await.unwrap();
            let r: Result<i64, Error> = db
                .tx(|tx| async move {
                    for _ in 0..veces {
                        assert!(Queue::sql(&tx).push(&saludo("ana"), Options::default()).await?);
                    }
                    sql!("SELECT count(*) FROM stroma_jobs").scalar(&tx).await
                })
                .await;
            assert_eq!((r.unwrap(), hay(&db).await), (veces, veces));
        }
        sql!("DELETE FROM stroma_jobs").exec(&db).await.unwrap();

        // What is undone takes it along, the whole or a part...
        let r: Result<(), Error> = db
            .tx(|tx| async move {
                Queue::sql(&tx).push(&saludo("ana"), Options::default()).await?;
                Err(Error::NotFound)
            })
            .await;
        assert!(r.is_err() && hay(&db).await == 0);
        let r: Result<(), Error> = db
            .tx(|tx| async move {
                Queue::sql(&tx).push(&saludo("ana"), Options::default()).await?;
                let parte: Result<(), Error> = tx
                    .tx(|dentro| async move {
                        Queue::sql(&dentro).push(&saludo("beto"), Options::default()).await?;
                        Err(Error::NotFound)
                    })
                    .await;
                assert!(parte.is_err());
                Ok(())
            })
            .await;
        r.unwrap();
        assert_eq!(hay(&db).await, 1);

        // And if the database refuses it, nothing is saved and `tx` says so.
        if db.dialect() == stroma::db::Dialect::Postgres {
            db.script("ALTER TABLE stroma_jobs ADD CONSTRAINT sin_beto CHECK (args NOT LIKE '%beto%')").await.unwrap();
            let r: Result<(), Error> = db
                .tx(|tx| async move {
                    sql!("INSERT INTO cosas VALUES (1)").exec(&tx).await?;
                    Queue::sql(&tx).push(&saludo("beto"), Options::default()).await?;
                    Ok(())
                })
                .await;
            assert!(matches!(r, Err(Error::Check(c)) if c == "sin_beto"));
            assert_eq!(sql!("SELECT count(*) FROM cosas").scalar::<i64>(&db).await.unwrap(), 0);

            // Inside a part, only that part is lost, and what comes later is still saved.
            let r: Result<(), Error> = db
                .tx(|tx| async move {
                    let parte: Result<(), Error> = tx
                        .tx(|dentro| async move {
                            Queue::sql(&dentro).push(&saludo("beto"), Options::default()).await?;
                            Ok(())
                        })
                        .await;
                    assert!(parte.is_err());
                    Queue::sql(&tx).push(&saludo("ana"), Options::default()).await?;
                    Ok(())
                })
                .await;
            r.unwrap();
            assert_eq!(hay(&db).await, 2);
            sql!("DELETE FROM stroma_jobs WHERE id = (SELECT max(id) FROM stroma_jobs)").exec(&db).await.unwrap();
        }
        Queue::sql(&db).push(&saludo("ana"), Options::default()).await.unwrap();
        assert_eq!(hay(&db).await, 2);
    }
}

/// Who gives up says so once, and each failure waits what it was told.
#[tokio::test]
async fn un_trabajo_que_se_rinde_avisa_y_espera_lo_elegido() {
    for db in databases("cola_espera").await {
        let reloj = Clock::fixed(1_800_000_000);
        let db = db.with_clock(reloj.clone());
        migrate(&db, &[queue::migrations()]).await.unwrap();
        let q = Queue::sql(&db);
        let oido = Buzon::default();
        let o = oido.clone();
        let w = Worker::new(q.clone())
            .on(|s: Saludo| async move { Err(if s.nombre == "lento" { Failed::retry_in(500, "luego") } else { Failed::retry("sin red") }) })
            .waits(&[10, 100])
            .on_failed(move |j, why| {
                o.lock().unwrap().push(format!("{} {why}", j.attempt));
                async { panic!("también el aviso puede fallar") }
            });
        q.push(&saludo("Ana"), Options { max_attempts: 4, ..Options::default() }).await.unwrap();
        for espera in [10, 100, 100] {
            assert_eq!(w.drain().await.unwrap(), 1);
            reloj.advance(espera - 1);
            assert_eq!(w.drain().await.unwrap(), 0);
            reloj.advance(1);
        }
        assert!(oido.lock().unwrap().is_empty());
        assert_eq!(w.drain().await.unwrap(), 1);
        q.push(&saludo("lento"), Options { max_attempts: 2, ..Options::default() }).await.unwrap();
        assert_eq!(w.drain().await.unwrap(), 1);
        reloj.advance(499);
        assert_eq!(w.drain().await.unwrap(), 0);
        reloj.advance(1);
        assert_eq!(w.drain().await.unwrap(), 1);
        assert_eq!(*oido.lock().unwrap(), ["4 sin red", "2 luego"]);
        assert_eq!(q.counts().await.unwrap().failed, 2);
    }
}

/// The process may die in the middle of the notice, and then another worker gives it.
#[tokio::test]
async fn el_aviso_de_rendirse_no_se_pierde() {
    for db in databases("cola_aviso").await {
        let reloj = Clock::fixed(1_800_000_000);
        let db = db.with_clock(reloj.clone());
        migrate(&db, &[queue::migrations()]).await.unwrap();
        let q = Queue::sql(&db);
        q.push(&saludo("Ana"), Options { max_attempts: 1, ..Options::default() }).await.unwrap();
        let falla = || Worker::new(q.clone()).on(|_: Saludo| async { Err(Failed::retry("sin red")) });

        let muere = falla().on_failed(|_, _| std::future::pending());
        assert!(tokio::time::timeout(Duration::from_millis(300), muere.drain()).await.is_err());
        assert_eq!(q.counts().await.unwrap().failed, 0);

        let oido = Buzon::default();
        let o = oido.clone();
        let otro = falla().on_failed(move |j, _| {
            o.lock().unwrap().push(j.kind);
            async {}
        });
        assert_eq!(otro.drain().await.unwrap(), 0);
        reloj.advance(60);
        assert_eq!(otro.drain().await.unwrap(), 1);
        assert_eq!(oido.lock().unwrap().len(), 1);
        assert_eq!((q.counts().await.unwrap().failed, otro.drain().await.unwrap()), (1, 0));
    }
}
