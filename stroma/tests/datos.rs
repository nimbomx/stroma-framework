//! Queries, transactions and migrations on every database.

use stroma::db::{Dialect, Error, Json, MigrationError, Migrations, migrate, review, status, watch};
use stroma::jiff::Timestamp;
use stroma::jiff::civil::{Date, Time};
use stroma::prelude::*;
use stroma::testing::databases;
use stroma::uuid::Uuid;

#[derive(Row, Debug, PartialEq)]
struct Producto {
    id: i64,
    nombre: String,
    activo: bool,
    precio: i64,
    foto: Option<Vec<u8>>,
    #[row(json)]
    datos: Vec<String>,
}

fn modulos() -> Vec<Migrations> {
    vec![
        Migrations::new("tienda")
            .step("productos", "CREATE TABLE productos (id {id}, nombre TEXT NOT NULL UNIQUE, activo {bool} NOT NULL, foto {bytes}, datos {json}); INSERT INTO productos (nombre, activo, datos) VALUES ('a;b', TRUE, '[\"x\"]');")
            .step("precio", "ALTER TABLE productos ADD COLUMN precio {int} NOT NULL DEFAULT 0"),
        Migrations::new("notas").step("notas", "CREATE TABLE notas (id {id}, texto TEXT NOT NULL)"),
    ]
}

#[tokio::test]
async fn cada_modulo_lleva_su_cuenta() {
    for db in databases("datos").await {
        assert_eq!(migrate(&db, &modulos()).await.unwrap(), 3);
        assert_eq!(migrate(&db, &modulos()).await.unwrap(), 0);
        assert!(status(&db, &modulos()).await.unwrap().iter().all(|s| s.applied));

        let editada = [Migrations::new("notas").step("notas", "CREATE TABLE notas (id {id})")];
        assert!(matches!(migrate(&db, &editada).await, Err(MigrationError::Changed { version: 1, .. })));
        let mala = [Migrations::new("mala").step("mala", "CREATE TABLE a_medias (id {id}); SELECT * FROM no_existe;")];
        assert!(matches!(migrate(&db, &mala).await, Err(MigrationError::Failed { .. })));
        // Nothing of the one that failed stayed...
        db.script("CREATE TABLE a_medias (id INTEGER)").await.unwrap();

        let p: Producto = sql!("SELECT * FROM productos").one(&db).await.unwrap();
        assert_eq!(p, Producto { id: 1, nombre: "a;b".into(), activo: true, precio: 0, foto: None, datos: vec!["x".into()] });

        let malo = "'; DROP TABLE productos; --";
        let (foto, datos) = (Some(vec![1u8, 2]), Json(vec!["á"]));
        sql!("INSERT INTO productos (nombre, activo, foto, datos) VALUES ({malo}, {false}, {foto}, {datos})").exec(&db).await.unwrap();
        let ids: Vec<i64> = sql!("SELECT id FROM productos WHERE id IN ({vec![1i64, 2, 9]}) AND nombre <> {\"x\"} ORDER BY id").scalars(&db).await.unwrap();
        assert_eq!(ids, [1, 2]);
        assert_eq!(sql!("SELECT count(*) FROM productos WHERE id IN ({Vec::<i64>::new()})").scalar::<i64>(&db).await.unwrap(), 0);
        let r = sql!("INSERT INTO productos (nombre, activo) VALUES ({malo}, TRUE)").exec(&db).await;
        assert!(matches!(r, Err(Error::Unique(_))));
        assert!(matches!(sql!("SELECT * FROM productos WHERE id = 99").one::<Producto>(&db).await, Err(Error::NotFound)));
    }
}

#[tokio::test]
async fn una_transaccion_queda_entera_o_no_queda() {
    for db in databases("tx").await {
        migrate(&db, &modulos()).await.unwrap();
        let cuenta = || async { sql!("SELECT count(*) FROM notas").scalar::<i64>(&db).await.unwrap() };
        let r: Result<(), Error> = db
            .tx(|tx| async move {
                sql!("INSERT INTO notas (texto) VALUES ('a')").exec(&tx).await?;
                Err(Error::NotFound)
            })
            .await;
        assert!(r.is_err());
        assert_eq!(cuenta().await, 0);

        // One inside another only undoes its own part, even after a query that failed...
        db.tx(|tx| async move {
            sql!("INSERT INTO notas (texto) VALUES ('b')").exec(&tx).await?;
            let dentro = tx
                .tx(|tx| async move {
                    sql!("INSERT INTO notas (texto) VALUES ('c')").exec(&tx).await?;
                    sql!("INSERT INTO notas (id, texto) VALUES (1, NULL)").exec(&tx).await
                })
                .await;
            assert!(dentro.is_err());
            sql!("INSERT INTO notas (texto) VALUES ('d')").exec(&tx).await
        })
        .await
        .unwrap();
        assert_eq!(cuenta().await, 2);

        // The database of a transaction that ended says so...
        let mut fuga = None;
        db.tx(|tx| {
            fuga = Some(tx);
            async { Ok::<_, Error>(()) }
        })
        .await
        .unwrap();
        assert!(sql!("SELECT 1").exec(&fuga.unwrap()).await.is_err());
    }
}

async fn en_postgres(name: &str) -> Option<Db> {
    databases(name).await.into_iter().find(|d| d.dialect() == stroma::db::Dialect::Postgres)
}

/// PostgreSQL restarts, and the pool notices by itself.
#[tokio::test]
async fn una_conexion_que_se_cayo_se_cambia_sola() {
    let Some(db) = en_postgres("caida").await else { return };
    let mio: i32 = sql!("SELECT pg_backend_pid()").scalar(&db).await.unwrap();
    assert_eq!(sql!("SELECT pg_backend_pid()").scalar::<i32>(&db).await.unwrap(), mio);
    let aparte = db.postgres().unwrap().connect().await.unwrap();
    aparte.execute("SELECT pg_terminate_backend($1)", &[&mio]).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert_ne!(sql!("SELECT pg_backend_pid()").scalar::<i32>(&db).await.unwrap(), mio);
}

/// Whoever cancels leaves nothing behind, and does not get more connections than the pool has.
#[tokio::test]
async fn cancelar_no_deja_nada_a_medias() {
    use std::time::{Duration, Instant};
    let Some(db) = en_postgres("cancela").await else { return };
    db.script("CREATE TABLE cosas (id INT)").await.unwrap();
    let start = Instant::now();
    let corta = Duration::from_millis(50);
    for _ in 0..4 {
        assert!(tokio::time::timeout(corta, sql!("SELECT pg_sleep(1)").exec(&db)).await.is_err());
    }
    // The four are still ending, so this one waits for its turn...
    assert_eq!(sql!("SELECT 1").scalar::<i32>(&db).await.unwrap(), 1);
    assert!(start.elapsed() > Duration::from_millis(900));

    let a_medias = db.tx(|tx| async move {
        sql!("INSERT INTO cosas VALUES (1)").exec(&tx).await?;
        std::future::pending::<Result<(), Error>>().await
    });
    assert!(tokio::time::timeout(corta, a_medias).await.is_err());
    tokio::time::sleep(corta).await;
    assert_eq!(sql!("SELECT count(*) FROM cosas").scalar::<i64>(&db).await.unwrap(), 0);
    // If the transaction were still open, nobody else would see this one...
    sql!("INSERT INTO cosas VALUES (2)").exec(&db).await.unwrap();
    let otros: i64 = db.postgres().unwrap().connect().await.unwrap().query_one("SELECT count(*) FROM prueba_cancela.cosas", &[]).await.unwrap().get(0);
    assert_eq!(otros, 1);
}

/// PostgreSQL undoes everything after a failure and still answers well to `COMMIT`.
#[tokio::test]
async fn una_falla_ignorada_no_parece_guardada() {
    let Some(db) = en_postgres("ignorada").await else { return };
    db.script("CREATE TABLE cosas (id INT PRIMARY KEY)").await.unwrap();
    let r: Result<(), Error> = db
        .tx(|tx| async move {
            sql!("INSERT INTO cosas VALUES (1)").exec(&tx).await?;
            let _ = sql!("INSERT INTO cosas VALUES (1)").exec(&tx).await;
            Ok(())
        })
        .await;
    assert!(r.is_err());
    // Inside a savepoint the failure is only of that part...
    let r: Result<(), Error> = db
        .tx(|tx| async move {
            sql!("INSERT INTO cosas VALUES (1)").exec(&tx).await?;
            let _ = tx.tx(|t| async move { sql!("INSERT INTO cosas VALUES (1)").exec(&t).await }).await;
            Ok(())
        })
        .await;
    r.unwrap();
    assert_eq!(sql!("SELECT count(*) FROM cosas").scalar::<i64>(&db).await.unwrap(), 1);
}

/// Many short reads share a connection, and a slow one does not stop the rest.
#[tokio::test]
async fn las_lecturas_cortas_viajan_juntas() {
    use std::collections::HashSet;
    use std::time::{Duration, Instant};
    let Some(db) = en_postgres("carril").await else { return };
    let corta = |n: i64| sql!("SELECT {n} + 1, pg_backend_pid()");
    for n in 0..4 {
        corta(n).one::<(i64, i32)>(&db).await.unwrap();
    }
    let todas = stroma::futures_util::future::join_all((0..50).map(|n| corta(n).one::<(i64, i32)>(&db))).await;
    let todas: Vec<_> = todas.into_iter().map(Result::unwrap).collect();
    assert!(todas.iter().enumerate().all(|(i, t)| t.0 == i as i64 + 1), "cada quien recibe lo suyo");
    assert_eq!(todas.iter().map(|t| t.1).collect::<HashSet<_>>().len(), 1);

    // If their connection falls, the next ones open another...
    let aparte = db.postgres().unwrap().connect().await.unwrap();
    aparte.execute("SELECT pg_terminate_backend($1)", &[&todas[0].1]).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_ne!(corta(1).one::<(i64, i32)>(&db).await.unwrap().1, todas[0].1);

    // The same text can be quick for a while and slow one day...
    let duerme = |s: f64| sql!("SELECT clock_timestamp()::text, (SELECT count(*) FROM generate_series(1, ({s} * 1000000)::bigint))");
    for _ in 0..4 {
        duerme(0.0).one::<(String, i64)>(&db).await.unwrap();
    }
    let otra = db.clone();
    let lenta = tokio::spawn(async move { duerme(3.0).one::<(String, i64)>(&otra).await });
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(!lenta.is_finished(), "la consulta lenta no fue lenta");
    let start = Instant::now();
    corta(1).one::<(i64, i32)>(&db).await.unwrap();
    assert!(start.elapsed() < Duration::from_millis(100) && !lenta.is_finished());
    assert_eq!(lenta.await.unwrap().unwrap().1, 3_000_000);

    // A transaction never shares, so nobody else falls into it...
    db.script("CREATE TABLE cosas (id INT)").await.unwrap();
    let r: Result<i64, Error> = db
        .tx(|tx| async move {
            sql!("INSERT INTO cosas VALUES (1)").exec(&tx).await?;
            sql!("SELECT count(*) FROM cosas").scalar(&tx).await
        })
        .await;
    assert_eq!(r.unwrap(), 1);
}

/// A migration changes a table that the program was reading.
#[tokio::test]
async fn una_tabla_que_cambia_no_rompe_lo_preparado() {
    let Some(db) = en_postgres("cambia").await else { return };
    db.script("CREATE TABLE cosas (id INT); INSERT INTO cosas VALUES (7)").await.unwrap();
    for tipo in ["TEXT", "BIGINT", "TEXT"] {
        for _ in 0..5 {
            assert_eq!(sql!("SELECT * FROM cosas").all::<Cosa>(&db).await.unwrap().len(), 1);
        }
        db.postgres()
            .unwrap()
            .connect()
            .await
            .unwrap()
            .batch_execute(&format!(
                "ALTER TABLE prueba_cambia.cosas ADD COLUMN x{} INT; ALTER TABLE prueba_cambia.cosas ALTER COLUMN id TYPE {tipo} USING id::{tipo}",
                tipo.to_lowercase()
            ))
            .await
            .ok();
    }
}

struct Cosa;
impl stroma::db::Record for Cosa {
    fn from_row(_: &stroma::db::Columns<'_>) -> Result<Self, Error> {
        Ok(Self)
    }
}

#[derive(Row, Debug, PartialEq, Clone)]
struct Cita {
    id: Uuid,
    empieza: Timestamp,
    dia: Date,
    abre: Time,
    minutos: i64,
    corto: i32,
    nota: Option<Uuid>,
    termina: Option<Timestamp>,
}

#[tokio::test]
async fn los_tipos_propios_van_y_vuelven() {
    for db in databases("tipos").await {
        let corto = if db.dialect() == stroma::db::Dialect::Postgres { "INTEGER, corto SMALLINT" } else { "INTEGER, corto INTEGER" };
        let t = Migrations::new("tipos").step(
            "citas",
            format!("CREATE TABLE citas (id {{uuid}} PRIMARY KEY, empieza {{timestamp}} NOT NULL, dia {{date}} NOT NULL, abre {{time}} NOT NULL, minutos {corto}, nota {{uuid}}, termina {{timestamp}})").leak() as &str,
        );
        migrate(&db, &[t]).await.unwrap();
        let c = Cita {
            id: Uuid::now_v7(),
            empieza: "2026-12-31T23:30:00.25Z".parse().unwrap(),
            dia: "2026-12-31".parse().unwrap(),
            abre: "09:30".parse().unwrap(),
            minutos: 45,
            corto: 7,
            nota: None,
            termina: None,
        };
        let guarda = |c: Cita| {
            sql!(
                "INSERT INTO citas (id, empieza, dia, abre, minutos, corto, nota, termina)
                 VALUES ({c.id}, {c.empieza}, {c.dia}, {c.abre}, {c.minutos}, {c.corto}, {c.nota}, {c.termina}) RETURNING *"
            )
        };
        assert_eq!(guarda(c.clone()).one::<Cita>(&db).await.unwrap(), c);
        let otra = Cita { id: Uuid::new_v4(), empieza: "2026-12-31T23:30:01Z".parse().unwrap(), nota: Some(c.id), termina: Some(c.empieza), ..c.clone() };
        assert_eq!(guarda(otra.clone()).one::<Cita>(&db).await.unwrap(), otra);

        // They compare as what they are, and an `IN` takes several...
        let limite: Timestamp = "2026-12-31T23:30:00.5Z".parse().unwrap();
        assert_eq!(sql!("SELECT id FROM citas WHERE empieza > {limite}").scalars::<Uuid>(&db).await.unwrap(), [otra.id]);
        let ids = vec![c.id, otra.id];
        let abre: Time = "10:00".parse().unwrap();
        let n = sql!("SELECT count(*) FROM citas WHERE id IN ({ids}) AND abre < {abre} AND dia = {c.dia}").scalar::<i64>(&db).await.unwrap();
        assert_eq!(n, 2);
        assert_eq!(sql!("SELECT termina FROM citas ORDER BY empieza").scalars::<Option<Timestamp>>(&db).await.unwrap(), [None, Some(c.empieza)]);

        // A short number is what a function that takes a `smallint` finds, and it still widens alone...
        if db.dialect() == stroma::db::Dialect::Postgres {
            db.script("CREATE FUNCTION corta(n SMALLINT) RETURNS SMALLINT LANGUAGE sql AS 'SELECT n'").await.unwrap();
            let (n, nada) = (7_i16, None::<i16>);
            assert_eq!(sql!("SELECT corta({n})").scalar::<i16>(&db).await.unwrap(), 7);
            assert_eq!(sql!("SELECT corta({nada})").scalar::<Option<i16>>(&db).await.unwrap(), None);
            assert_eq!(sql!("SELECT count(*) FROM citas WHERE minutos > {n} AND corto = {n}").scalar::<i64>(&db).await.unwrap(), 2);
        }

        // Every width of a number is read as the one that is asked, unless it does not fit.
        assert_eq!(sql!("SELECT minutos, corto FROM citas").one::<(i32, i64)>(&db).await.unwrap(), (45, 7));
        sql!("UPDATE citas SET minutos = 70000").exec(&db).await.unwrap();
        assert!(matches!(sql!("SELECT minutos FROM citas").scalar::<i16>(&db).await, Err(Error::Failed(e)) if e.contains("no cabe")));
        assert!(
            matches!(sql!("SELECT minutos FROM citas").scalar::<String>(&db).await, Err(Error::Failed(_))) || db.dialect() != stroma::db::Dialect::Postgres
        );
    }
}

#[tokio::test]
async fn la_base_dice_que_regla_se_rompio() {
    for db in databases("reglas").await {
        db.script("CREATE TABLE cupos (n INTEGER CONSTRAINT cupo_positivo CHECK (n > 0))").await.unwrap();
        assert!(matches!(sql!("INSERT INTO cupos VALUES (0)").exec(&db).await, Err(Error::Check(c)) if c == "cupo_positivo"));
    }
    let Some(db) = en_postgres("encima").await else { return };
    db.script(
        "CREATE TYPE estado AS ENUM ('libre', 'tomada');
         CREATE TABLE turnos (rato TSTZRANGE NOT NULL, estado estado NOT NULL DEFAULT 'tomada', CONSTRAINT sin_encimar EXCLUDE USING gist (rato WITH &&))",
    )
    .await
    .unwrap();
    let turno = |de: &str, minutos: i32| {
        let de: Timestamp = de.parse().unwrap();
        sql!("INSERT INTO turnos (rato) VALUES (tstzrange({de}, {de} + make_interval(mins => {minutos}))) RETURNING estado")
    };
    assert_eq!(turno("2026-12-31T10:00:00Z", 30).scalar::<String>(&db).await.unwrap(), "tomada");
    let r = turno("2026-12-31T10:15:00Z", 30).exec(&db).await;
    assert!(matches!(&r, Err(Error::Overlap(c)) if c == "sin_encimar"));
    assert_eq!(Problem::from(r.unwrap_err()).status, 409);
    assert_eq!(turno("2026-12-31T10:30:00Z", 30).exec(&db).await.unwrap(), 1);
    let libre = "libre";
    assert_eq!(sql!("UPDATE turnos SET estado = CAST({libre} AS estado)").exec(&db).await.unwrap(), 2);
}

#[tokio::test]
async fn una_prueba_tiene_su_propia_base() {
    for _ in 0..2 {
        let Some(db) = stroma::testing::postgres("aparte").await else { return };
        assert_eq!(sql!("SELECT current_database()::text").scalar::<String>(&db).await.unwrap(), "prueba_aparte");
        db.script("CREATE FUNCTION uno() RETURNS int LANGUAGE sql SET search_path = public AS 'SELECT 1'").await.unwrap();
        assert_eq!(sql!("SELECT uno()").scalar::<i64>(&db).await.unwrap(), 1);
    }
}

#[tokio::test]
async fn una_regla_por_fila_sin_indice_se_nota() {
    for db in databases("datos_reglas").await {
        if db.dialect() == Dialect::Sqlite {
            assert!(review(&db).await.unwrap().is_empty());
            continue;
        }
        db.script(
            "CREATE TABLE citas (id BIGINT PRIMARY KEY, negocio_id BIGINT NOT NULL, dia DATE);
             CREATE TABLE clientes (negocio_id BIGINT NOT NULL, id BIGINT NOT NULL, PRIMARY KEY (negocio_id, id));
             CREATE TABLE libres (negocio_id BIGINT NOT NULL);
             ALTER TABLE citas ENABLE ROW LEVEL SECURITY;
             ALTER TABLE clientes ENABLE ROW LEVEL SECURITY;
             CREATE POLICY suyas ON citas USING (negocio_id = current_setting('app.negocio')::bigint);
             CREATE POLICY suyos ON clientes USING (negocio_id = current_setting('app.negocio')::bigint);
             CREATE POLICY nuevas ON citas FOR INSERT WITH CHECK (dia > '2026-01-01')",
        )
        .await
        .unwrap();
        // An index that has the column in second place does not help...
        db.script("CREATE INDEX ON citas (dia, negocio_id)").await.unwrap();
        let found = review(&db).await.unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("`citas`") && found[0].contains("CREATE INDEX ON citas (negocio_id)"), "{found:?}");
        db.script("CREATE INDEX ON citas (negocio_id, dia)").await.unwrap();
        assert_eq!(review(&db).await.unwrap(), Vec::<String>::new());
    }
}

#[tokio::test]
async fn se_ve_que_consultas_hizo_algo() {
    for db in databases("datos_vistas").await {
        let (salio, vistas) = watch(async {
            for n in 1..=3i64 {
                sql!(
                    "SELECT {n}
                      WHERE 1 = 1"
                )
                .scalar::<i64>(&db)
                .await?;
            }
            db.tx(|tx| async move { sql!("SELECT 2").exec(&tx).await }).await
        })
        .await;
        salio.unwrap();
        let textos: Vec<&str> = vistas.iter().map(|v| v.sql.as_str()).collect();
        assert_eq!(textos.iter().filter(|t| t.ends_with("WHERE 1 = 1") && !t.contains('\n')).count(), 3, "{textos:?}");
        assert!(textos.contains(&"SELECT 2"));
        // Outside of it nobody looks...
        sql!("SELECT 1").exec(&db).await.unwrap();
    }
}
