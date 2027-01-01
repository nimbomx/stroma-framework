//! Migrations as files: genesis for a new database, groups, the freezer, and every way of going back.

use std::path::{Path, PathBuf};

use stroma::db::{Error, Harm, MigrationError, Migrations, Piece, Place, genesis, group, migrate, places, plan, status, to_files, ungroup};
use stroma::{Db, sql, testing};

/// Two databases, each one whole: what joins them makes others next to them.
async fn bases(name: &str) -> Vec<Db> {
    let mut all = vec![Db::memory().await];
    all.extend(testing::postgres(name).await);
    all
}

/// A folder of migrations, deleted at the end.
struct Carpeta(PathBuf);

impl Carpeta {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let c = Self(std::env::temp_dir().join(format!("stroma-{name}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&c.0);
        std::fs::create_dir_all(c.0.join("m")).unwrap();
        files.iter().for_each(|(n, t)| c.pon(n, t));
        c
    }
    fn pon(&self, name: &str, text: &str) {
        std::fs::write(self.0.join("m").join(name), text).unwrap();
    }
    fn lee_uno(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join("m").join(name)).unwrap()
    }
    fn lista(&self, sub: &str) -> Vec<String> {
        let Ok(d) = std::fs::read_dir(self.0.join("m").join(sub)) else { return vec![] };
        let mut all: Vec<_> = d.map(|e| e.unwrap()).filter(|e| e.path().is_file()).map(|e| e.file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }
    fn todo(&self) -> Vec<(String, String)> {
        let of = |sub: &str| self.lista(sub).into_iter().map(|n| format!("{sub}{n}")).collect::<Vec<_>>();
        of("").into_iter().chain(of("freezer/")).map(|n| (n.clone(), self.lee_uno(&n))).collect()
    }
    /// What `migrations!` would write now.
    fn lee(&self, module: &'static str) -> Migrations {
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let files: Vec<_> = self.lista("").into_iter().map(|n| (leak(n.clone()), leak(self.lee_uno(&n)))).collect();
        Migrations::in_folder(module, leak(self.0.to_str().unwrap().into()), "m", Box::leak(files.into_boxed_slice()))
    }
}
impl Drop for Carpeta {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const LIBROS: [(&str, &str); 6] = [
    ("0001-autores.sql", "CREATE TABLE autores (id {id}, nombre TEXT NOT NULL UNIQUE)"),
    ("0002-libros.sql", "CREATE TABLE libros (id {id}, autor {int} NOT NULL REFERENCES autores (id), titulo TEXT NOT NULL, sobra TEXT)"),
    ("0003-dos-autores.sql", "INSERT INTO autores (nombre) VALUES ('Ana; la ''primera'''), ('Beto -- el segundo')"),
    ("0004-ano.sql", "ALTER TABLE libros ADD COLUMN ano {int} NOT NULL DEFAULT 0;\nUPDATE libros SET ano = 1900 WHERE titulo LIKE '%viejo%'\n"),
    ("0005-sin-sobra.sql", "ALTER TABLE libros DROP COLUMN sobra; -- ya no se usa"),
    ("0006-por-autor.sql", "CREATE INDEX libros_autor ON libros (autor, ano);\nCREATE VIEW titulos AS SELECT titulo FROM libros"),
];

async fn lugar(db: &Db, m: &Migrations) -> Place {
    places(db, std::slice::from_ref(m)).await.unwrap().remove(0)
}

/// What `migrate` would run, such as `genesis 0001..0004`.
async fn sigue(db: &Db, m: &Migrations) -> Vec<String> {
    let name = |p: &Piece| match p {
        Piece::One => "una",
        Piece::Group => "grupo",
        Piece::Genesis => "genesis",
    };
    lugar(db, m).await.next.iter().map(|s| format!("{} {}..{}", name(&s.piece), s.from, s.to)).collect()
}

async fn corre(db: &Db, m: &Migrations) -> u64 {
    migrate(db, std::slice::from_ref(m)).await.unwrap()
}

fn args(all: &[&str]) -> Vec<String> {
    all.iter().map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn una_base_nueva_corre_genesis() {
    for (i, (db, otra)) in bases("genesis_a").await.into_iter().zip(bases("genesis_b").await).enumerate() {
        let c = Carpeta::new(&format!("genesis{i}"), &LIBROS);
        let antes = c.lee("libros");
        let plan = genesis(&db, None, std::slice::from_ref(&antes), None, Some("5")).await.unwrap();
        // Nothing changes until `write`.
        assert_eq!(c.lista(""), LIBROS.map(|(n, _)| n));
        plan.write().unwrap();
        let mine = if i == 0 { "genesis.sqlite.sql" } else { "genesis.postgres.sql" };
        assert!(c.lista("").contains(&mine.to_string()) && c.lista("").contains(&"0006-por-autor.sql".to_string()));
        assert_eq!(c.lista("freezer/"), LIBROS[..5].iter().map(|(n, _)| *n).collect::<Vec<_>>());
        let text = c.lee_uno(mine);
        assert!(!text.contains("sobra TEXT") && !text.contains("UPDATE"), "{text}");

        let m = c.lee("libros");
        assert_eq!(sigue(&db, &m).await, ["genesis 0001..0005", "una 0006..0006"]);
        assert_eq!(corre(&db, &m).await, 2);
        assert_eq!(corre(&otra, &antes).await, 6);
        // Both say that they ran the same, so either program works with either database...
        assert!(status(&db, std::slice::from_ref(&m)).await.unwrap().iter().all(|s| s.applied));
        for (b, m) in [(&db, &antes), (&db, &m), (&otra, &m)] {
            assert_eq!(corre(b, m).await, 0);
        }
        for b in [&db, &otra] {
            let quienes: Vec<(i64, String)> = sql!("SELECT id, nombre FROM autores ORDER BY id").all(b).await.unwrap();
            assert_eq!(quienes, [(1, "Ana; la 'primera'".to_string()), (2, "Beto -- el segundo".to_string())]);
            // The counter goes on after the rows that were already there.
            sql!("INSERT INTO autores (nombre) VALUES ('Carla')").exec(b).await.unwrap();
            assert_eq!(sql!("SELECT id FROM autores WHERE nombre = 'Carla'").scalar::<i64>(b).await.unwrap(), 3);
            assert!(matches!(sql!("INSERT INTO libros (autor, titulo) VALUES (99, 'x')").exec(b).await, Err(Error::Reference(_))));
        }
        c.pon("0007-precio.sql", "ALTER TABLE libros ADD COLUMN precio {int}");
        assert_eq!(sigue(&db, &c.lee("libros")).await, ["una 0007..0007"]);
        assert_eq!(corre(&db, &c.lee("libros")).await, 1);
    }
}

#[tokio::test]
async fn una_base_a_medias_termina_con_el_freezer() {
    for (i, (db, otra)) in bases("medias_a").await.into_iter().zip(bases("medias_b").await).enumerate() {
        let c = Carpeta::new(&format!("medias{i}"), &LIBROS[..3]);
        corre(&db, &c.lee("libros")).await;
        sql!("INSERT INTO libros (autor, titulo, sobra) VALUES (1, 'un viejo libro', 'x')").exec(&db).await.unwrap();
        LIBROS[3..].iter().for_each(|(n, t)| c.pon(n, t));
        genesis(&db, None, &[c.lee("libros")], None, None).await.unwrap().write().unwrap();
        let m = c.lee("libros");
        // Without the freezer it stops, and it says what it needs.
        std::fs::rename(c.0.join("m/freezer"), c.0.join("lejos")).unwrap();
        let why = lugar(&db, &m).await.stuck.unwrap();
        assert!(why.contains("de la 0004 a la 0006") && why.contains("m/freezer"), "{why}");
        assert!(matches!(migrate(&db, std::slice::from_ref(&m)).await, Err(MigrationError::Files { .. })));
        std::fs::rename(c.0.join("lejos"), c.0.join("m/freezer")).unwrap();
        let good = c.lee_uno("freezer/0005-sin-sobra.sql");
        c.pon("freezer/0005-sin-sobra.sql", "DROP TABLE libros");
        assert!(migrate(&db, std::slice::from_ref(&m)).await.unwrap_err().to_string().contains("la 0005 cambió"));
        assert_eq!(lugar(&db, &m).await.all[0].applied, 3);
        c.pon("freezer/0005-sin-sobra.sql", &good);

        assert_eq!(sigue(&db, &m).await, ["una 0004..0004", "una 0005..0005", "una 0006..0006"]);
        assert_eq!(corre(&db, &m).await, 3);
        // The change of data that a new database does not need did happen here.
        assert_eq!(sql!("SELECT ano FROM libros").scalar::<i64>(&db).await.unwrap(), 1900);
        // A database with tables of somebody else is not a new one.
        sql!("CREATE TABLE ajena (id INTEGER)").exec(&otra).await.unwrap();
        assert_eq!(sigue(&otra, &m).await.len(), 6);
        assert_eq!(corre(&otra, &m).await, 6);
    }
}

#[tokio::test]
async fn un_grupo_sirve_donde_ya_hay_datos() {
    for (i, (db, otra)) in bases("grupo_a").await.into_iter().zip(bases("grupo_b").await).enumerate() {
        let c = Carpeta::new(&format!("grupo{i}"), &LIBROS);
        let first = Carpeta::new(&format!("grupo{i}_antes"), &LIBROS[..3]);
        for b in [&db, &otra] {
            corre(b, &first.lee("libros")).await;
            sql!("INSERT INTO libros (autor, titulo) VALUES (2, 'otro viejo')").exec(b).await.unwrap();
        }
        first.pon(LIBROS[3].0, LIBROS[3].1);
        corre(&otra, &first.lee("libros")).await;
        group(&db, &[c.lee("libros")], None, "ediciones", &args(&["0004..0006"])).await.unwrap().write().unwrap();
        // A group has its migrations inside, so a database that is halfway does not need the freezer.
        std::fs::remove_dir_all(c.0.join("m/freezer")).unwrap();
        let m = c.lee("libros");
        assert_eq!(c.lista(""), ["0001-autores.sql", "0002-libros.sql", "0003-dos-autores.sql", "0004-0006-ediciones.sql"]);
        assert_eq!(sigue(&db, &m).await, ["grupo 0004..0006"]);
        assert_eq!(sigue(&otra, &m).await, ["una 0005..0005", "una 0006..0006"]);
        assert_eq!((corre(&db, &m).await, corre(&otra, &m).await), (1, 2));
        for b in [&db, &otra] {
            assert_eq!(sql!("SELECT ano FROM libros").scalar::<i64>(b).await.unwrap(), 1900);
            assert!(sigue(b, &m).await.is_empty());
        }
        // And undoing it does not need it either.
        ungroup(&[m], None, "ediciones").unwrap();
    }
}

#[tokio::test]
async fn se_deshace_en_cualquier_orden() {
    let db = Db::memory().await;
    let c = Carpeta::new("orden", &LIBROS);
    let start = c.todo();
    let now = || [c.lee("libros")];
    genesis(&db, None, &now(), None, Some("0002")).await.unwrap().write().unwrap();
    let one = c.todo();
    // After genesis, and a group inside of a newer genesis.
    group(&db, &now(), None, "autores-y-ano", &args(&["3", "4"])).await.unwrap().write().unwrap();
    let two = c.todo();
    assert!(genesis(&db, None, &now(), None, Some("3")).await.unwrap_err().to_string().contains("dentro del grupo autores-y-ano (0003..0004)"));
    genesis(&db, None, &now(), None, Some("5")).await.unwrap().write().unwrap();
    assert_eq!(c.lista(""), ["0006-por-autor.sql", "genesis.sqlite.sql"]);
    assert!(ungroup(&now(), None, "autores-y-ano").unwrap_err().to_string().contains("dentro de genesis"));
    c.pon("0007-otra.sql", "CREATE TABLE otra (id {id})");
    assert!(group(&db, &now(), None, "autores-y-ano", &args(&["6", "7"])).await.unwrap_err().to_string().contains("Ya hay un grupo"));
    std::fs::remove_file(c.0.join("m/0007-otra.sql")).unwrap();
    assert_eq!(corre(&Db::memory().await, &now()[0]).await, 2);
    // Genesis goes back to its migrations, and the group comes back as a group.
    ungroup(&now(), None, "genesis").unwrap().write().unwrap();
    assert_eq!(c.lista(""), ["0001-autores.sql", "0002-libros.sql", "0003-0004-autores-y-ano.sql", "0005-sin-sobra.sql", "0006-por-autor.sql"]);
    assert_eq!(c.lista("freezer/"), ["0003-dos-autores.sql", "0004-ano.sql"]);
    // From there, both roads end where they began.
    genesis(&db, None, &now(), None, Some("2")).await.unwrap().write().unwrap();
    assert_eq!(c.todo(), two);
    ungroup(&now(), None, "autores-y-ano").unwrap().write().unwrap();
    assert_eq!(c.todo(), one);
    ungroup(&now(), None, "genesis").unwrap().write().unwrap();
    assert_eq!(c.todo(), start);
    // The same, the group first.
    group(&db, &now(), None, "primero", &args(&["1..3"])).await.unwrap().write().unwrap();
    genesis(&db, None, &now(), None, None).await.unwrap().write().unwrap();
    ungroup(&now(), None, "genesis").unwrap().write().unwrap();
    ungroup(&now(), None, "primero").unwrap().write().unwrap();
    assert_eq!(c.todo(), start);
}

#[tokio::test]
async fn se_detiene_antes_de_tocar_nada() {
    for (i, db) in bases("cambios").await.into_iter().enumerate() {
        let c = Carpeta::new(&format!("cambios{i}"), &LIBROS[..4]);
        group(&db, &[c.lee("libros")], None, "fin", &args(&["3,4"])).await.unwrap().write().unwrap();
        genesis(&db, None, &[c.lee("libros")], None, Some("2")).await.unwrap().write().unwrap();
        let first = Migrations::new("otro").step("otra", "CREATE TABLE otra (id {id})");
        let all = c.todo();
        let edit = async |name: &str, from: &str, to: &str| {
            let text = &all.iter().find(|(n, _)| n == name).unwrap().1;
            c.pon(name, &text.replace(from, to));
            let e = migrate(&db, &[first.clone(), c.lee("libros")]).await.unwrap_err().to_string();
            c.pon(name, text);
            assert_eq!(sql!("SELECT count(*) FROM stroma_migrations").scalar::<i64>(&db).await.unwrap(), 0);
            e
        };
        let mine = if i == 0 { "genesis.sqlite.sql" } else { "genesis.postgres.sql" };
        assert!(edit(mine, "TABLE autores", "TABLE autoras").await.contains("no se edita"));
        assert!(edit("0003-0004-fin.sql", "1900", "1901").await.contains("la 0004 cambió"));
        c.pon("0002-libros.sql", LIBROS[1].1);
        assert!(migrate(&db, &[c.lee("libros")]).await.unwrap_err().to_string().contains("se enciman"));
        std::fs::remove_file(c.0.join("m/0002-libros.sql")).unwrap();
        // Windows may change the ends of the lines.
        for (n, t) in &all {
            c.pon(n, &t.replace('\n', "\r\n"));
        }
        assert_eq!(corre(&db, &c.lee("libros")).await, 2);
        // A database that ran something else says so before running what is missing of another module.
        let otra = Migrations::new("libros").step("autores", "CREATE TABLE autores (id {id})");
        let e = migrate(&db, &[first, otra]).await.unwrap_err();
        assert!(matches!(e, MigrationError::Changed { module: "libros", version: 1, .. }), "{e}");
        assert_eq!(sql!("SELECT count(*) FROM stroma_migrations WHERE module = 'otro'").scalar::<i64>(&db).await.unwrap(), 0);
    }
}

#[tokio::test]
async fn lo_que_cambia_cada_vez_no_se_congela() {
    for (i, db) in bases("azar").await.into_iter().enumerate() {
        let (chance, now) = if i == 1 { ("gen_random_uuid()::text", "now()::text") } else { ("(lower(hex(randomblob(16))))", "CURRENT_TIMESTAMP") };
        let try_it = async |table: &str, up: &str| {
            let c = Carpeta::new(&format!("azar{i}"), &[("1-llaves.sql", table), ("2-una.sql", up)]);
            group(&db, &[c.lee("llaves")], None, "g", &args(&["1..2"])).await.unwrap();
            let r = genesis(&db, None, &[c.lee("llaves")], None, None).await;
            r.map(|p| {
                p.write().unwrap();
                c.todo().into_iter().find(|(n, _)| n.starts_with("genesis")).unwrap().1
            })
        };
        // With a `DEFAULT`, each installation has its own.
        let table = format!("CREATE TABLE llaves (id {{id}}, creada TEXT NOT NULL DEFAULT {now}, llave TEXT NOT NULL DEFAULT {chance}, n {{int}})");
        let text = try_it(&table, "INSERT INTO llaves (n) VALUES (7)").await.unwrap();
        assert!(text.contains("(id, n)") || text.contains("(\"id\", \"n\")"), "{text}");
        // Without it, the same one would go to all of them.
        let table = "CREATE TABLE llaves (id {id}, llave TEXT)";
        let e = try_it(table, &format!("INSERT INTO llaves (llave) VALUES ({chance})")).await.unwrap_err().to_string();
        assert!(e.contains("llaves.llave") && e.contains("distinto en cada instalación"), "{e}");
        // The day does not change between two tries.
        let day = if i == 1 { "current_date::text" } else { "date('now')" };
        let e = try_it(table, &format!("INSERT INTO llaves (llave) VALUES ({day})")).await.unwrap_err().to_string();
        assert!(e.contains("fecha de hoy"), "{e}");
    }
}

#[tokio::test]
async fn dice_que_no_puede() {
    for (i, db) in bases("no").await.into_iter().enumerate() {
        let c = Carpeta::new(&format!("no{i}"), &LIBROS[..4]);
        let all = [stroma::auth::migrations(), c.lee("libros")];
        let no = async |name: &str, said: &[&str]| group(&db, &all, None, name, &args(said)).await.unwrap_err().to_string();
        assert!(no("g", &["1", "3", "4"]).await.contains("Falta la 0002"));
        assert!(no("g", &["4..2"]).await.contains("al revés"));
        assert!(no("g", &["2"]).await.contains("al menos dos"));
        assert!(no("g", &["2..9"]).await.contains("No hay una migración 9"));
        assert!(no("genesis", &["1..2"]).await.contains("no sirve como nombre"));
        assert!(genesis(&db, None, &all, Some("stroma.auth"), None).await.unwrap_err().to_string().contains("son de Stroma"));
        assert!(ungroup(&all, None, "g").unwrap_err().to_string().contains("no tiene grupos"));
        // It changes a table of another module, so genesis would not have it.
        let d = Carpeta::new(&format!("no{i}_otro"), &[("1-a.sql", "CREATE TABLE a (id {id})"), ("2-b.sql", "ALTER TABLE libros ADD COLUMN b TEXT")]);
        let both = [c.lee("libros"), d.lee("otro")];
        assert!(genesis(&db, None, &both, None, None).await.unwrap_err().to_string().contains("--module"));
        assert!(genesis(&db, None, &both, Some("otro"), None).await.unwrap_err().to_string().contains("de otro módulo"));
        group(&db, &both, Some("otro"), "g", &args(&["1", "2"])).await.unwrap();
        d.pon("3-mala.sql", "CREATE TABLE");
        assert!(genesis(&db, None, &both, Some("otro"), None).await.unwrap_err().to_string().contains("cambió desde que se compiló"));
        assert!(genesis(&db, None, &[c.lee("libros"), d.lee("otro")], Some("otro"), None).await.unwrap_err().to_string().contains("(mala)"));
        // Nothing reached the database itself.
        let n: i64 = if i == 1 {
            sql!("SELECT count(*) FROM pg_class WHERE relname IN ('libros', 'stroma_migrations')").scalar(&db).await.unwrap()
        } else {
            sql!("SELECT count(*) FROM sqlite_master").scalar(&db).await.unwrap()
        };
        assert_eq!(n, 0);
    }
}

#[tokio::test]
async fn las_del_codigo_pasan_a_archivos() {
    let db = Db::memory().await;
    let code = Migrations::new("salas").step("salas y más", "CREATE TABLE salas (id {id})").step_for(
        "índice",
        "CREATE INDEX a ON salas (id)",
        "CREATE INDEX b ON salas (id)",
    );
    corre(&db, &code).await;
    let c = Carpeta::new("codigo", &[]);
    let e = genesis(&db, None, std::slice::from_ref(&code), None, None).await.unwrap_err();
    assert!(e.to_string().contains("stroma optimize files --module salas"));
    let plan = to_files(&[code], None, Path::new(&c.0)).unwrap();
    plan.write().unwrap();
    std::fs::remove_dir(c.0.join("m")).unwrap();
    std::fs::rename(c.0.join("migraciones/salas"), c.0.join("m")).unwrap();
    assert_eq!(c.lista(""), ["0001-salas-y-más.sql", "0002-índice.postgres.sql", "0002-índice.sqlite.sql"]);
    assert_eq!(corre(&db, &c.lee("salas")).await, 0);
}

#[tokio::test]
async fn sqlite_conserva_lo_suyo() {
    let db = Db::memory().await;
    let c = Carpeta::new(
        "lite",
        &[
            (
                "1-nodos.sql",
                "CREATE TABLE nodos (id INTEGER PRIMARY KEY AUTOINCREMENT, padre INTEGER REFERENCES nodos (id), dato BLOB, peso REAL, doble REAL GENERATED ALWAYS AS (peso * 2) STORED)",
            ),
            (
                "2-filas.sql",
                "INSERT INTO nodos (id, dato, peso) VALUES (1, x'00ff', 0.1), (9, NULL, 1e300); INSERT INTO nodos (id, padre) VALUES (5, 9); DELETE FROM nodos WHERE id = 1",
            ),
            ("3-busca.sql", "CREATE VIRTUAL TABLE busca USING fts5(texto)"),
            (
                "4-avisa.sql",
                "CREATE TABLE avisos (n INTEGER); CREATE TRIGGER avisa AFTER INSERT ON nodos BEGIN INSERT INTO avisos VALUES (new.id); INSERT INTO busca VALUES ('a;b'); END; PRAGMA user_version = 4",
            ),
        ],
    );
    let keep = c.todo();
    genesis(&db, None, &[c.lee("x")], None, None).await.unwrap().write().unwrap();
    assert_eq!(corre(&db, &c.lee("x")).await, 1);
    sql!("INSERT INTO nodos (peso) VALUES (2)").exec(&db).await.unwrap();
    assert_eq!(sql!("SELECT n FROM avisos").scalars::<i64>(&db).await.unwrap(), [10]);
    ungroup(&[c.lee("x")], None, "genesis").unwrap().write().unwrap();
    assert_eq!(c.todo(), keep);
    c.pon("5-llena.sql", "INSERT INTO busca VALUES ('hola')");
    assert!(genesis(&db, None, &[c.lee("x")], None, None).await.unwrap_err().to_string().contains("tabla virtual"));
}

#[tokio::test]
async fn postgres_conserva_lo_suyo() {
    let Some(db) = testing::postgres("genesis_pg").await else { return };
    let base = Migrations::new("personas").step("personas", "CREATE TABLE personas (id {id}, correo TEXT)");
    let c = Carpeta::new(
        "pg",
        &[
            (
                "1-papeles.sql",
                "DO $$ BEGIN IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'prueba_union_lee') THEN CREATE ROLE prueba_union_lee NOLOGIN; END IF; END $$;
                 CREATE EXTENSION IF NOT EXISTS btree_gist; CREATE TYPE estado AS ENUM ('abierta', 'cerrada')",
            ),
            (
                "2-tablas.sql",
                "CREATE TABLE citas (id uuid PRIMARY KEY DEFAULT gen_random_uuid(), quien BIGINT NOT NULL REFERENCES personas (id), estado estado NOT NULL DEFAULT 'abierta', dura tstzrange NOT NULL, EXCLUDE USING gist (quien WITH =, dura WITH &&));
                 CREATE SEQUENCE folios START 100; CREATE TABLE ajustes (id INT GENERATED ALWAYS AS IDENTITY, clave TEXT, creado timestamptz NOT NULL DEFAULT now(), datos JSONB)",
            ),
            (
                "3-estado.sql",
                "ALTER TYPE estado ADD VALUE 'perdida' BEFORE 'cerrada'; INSERT INTO ajustes (clave, datos) VALUES ('public.a', '{\"id\": [1, 2]}'), ('b', NULL); SELECT nextval('folios')",
            ),
            (
                "4-reglas.sql",
                "CREATE FUNCTION cuantas() RETURNS BIGINT LANGUAGE sql SECURITY DEFINER SET search_path = public, pg_temp AS 'SELECT count(*) FROM public.citas';
                 ALTER TABLE citas ENABLE ROW LEVEL SECURITY, FORCE ROW LEVEL SECURITY;
                 CREATE POLICY suyas ON citas TO prueba_union_lee USING (quien = current_setting('app.quien', true)::bigint);
                 REVOKE ALL ON FUNCTION cuantas() FROM PUBLIC; GRANT EXECUTE ON FUNCTION cuantas() TO prueba_union_lee;
                 GRANT USAGE ON SCHEMA public TO prueba_union_lee; GRANT SELECT ON citas, personas TO prueba_union_lee; REVOKE ALL ON SCHEMA public FROM PUBLIC",
            ),
        ],
    );
    genesis(&db, None, &[base.clone(), c.lee("x")], Some("x"), None).await.unwrap().write().unwrap();
    assert_eq!(c.lista(""), ["genesis.postgres.sql"]);
    let text = c.lee_uno("genesis.postgres.sql");
    assert!(text.contains("CREATE ROLE prueba_union_lee"), "{text}");
    assert!(text.contains("search_path TO 'public'"), "{text}");
    assert_eq!(migrate(&db, &[base.clone(), c.lee("x")]).await.unwrap(), 2);
    assert_eq!(sql!("SELECT nextval('folios')").scalar::<i64>(&db).await.unwrap(), 101);
    sql!("INSERT INTO personas (correo) VALUES ('a')").exec(&db).await.unwrap();
    for good in [true, false] {
        let r = sql!("INSERT INTO citas (quien, estado, dura) VALUES (1, 'perdida', '[2027-01-01, 2027-01-02)')").exec(&db).await;
        assert_eq!(r.is_ok(), good);
    }
    assert_eq!(sql!("SELECT cuantas()").scalar::<i64>(&db).await.unwrap(), 1);
    // A value added to a type cannot be used until its transaction ends, and trying it says so instead of writing it.
    c.pon("5-rara.sql", "ALTER TYPE estado ADD VALUE 'rara'");
    c.pon("6-ya.sql", "ALTER TABLE citas ALTER estado SET DEFAULT 'rara'");
    let e = group(&db, &[base, c.lee("x")], Some("x"), "raras", &args(&["5", "6"])).await.unwrap_err();
    assert!(e.to_string().contains("rara"), "{e}");
}

#[tokio::test]
async fn el_plan_dice_lo_que_de_verdad_pasa() {
    for (i, db) in bases("plan").await.into_iter().enumerate() {
        let c = Carpeta::new(&format!("plan{i}"), &LIBROS);
        // With nothing inside there is nothing to lose, whatever the SQL says.
        let p = plan(&db, &[c.lee("libros")]).await.unwrap();
        assert!(p.risks.is_empty() && !p.needs_person, "{p}");
        // A database that Stroma did not make is not a new one.
        sql!("CREATE TABLE ajena (id INTEGER)").exec(&db).await.unwrap();
        assert!(!plan(&db, &[c.lee("libros")]).await.unwrap().undo.contains("Borra la base"));
        let antes = Carpeta::new(&format!("plan{i}_antes"), &LIBROS[..3]);
        corre(&db, &antes.lee("libros")).await;
        sql!("INSERT INTO libros (autor, titulo) VALUES (1, 'viejo')").exec(&db).await.unwrap();
        // The column that goes away is empty, so the only risk is the change of the rows.
        let p = plan(&db, &[c.lee("libros")]).await.unwrap();
        assert_eq!(p.risks.iter().map(|r| r.harm).collect::<Vec<_>>(), [Harm::Changes], "{p}");
        sql!("UPDATE libros SET sobra = 'algo'").exec(&db).await.unwrap();
        let q = plan(&db, &[c.lee("libros")]).await.unwrap();
        let r = &q.risks[1];
        assert_eq!(
            (r.harm, r.what.as_str(), r.migration.as_str()),
            (Harm::Loses, "Borra la columna sobra de libros, que tiene datos en 1 fila.", "libros 0005 sin-sobra")
        );
        assert!(q.needs_person && q.undo.contains("respaldo") && q.id != p.id);
        assert_eq!(q.id, plan(&db, &[c.lee("libros")]).await.unwrap().id);
        let said = serde_json::to_string(&q).unwrap();
        assert!(said.contains("ALTER TABLE libros DROP COLUMN sobra") && !said.contains("127.0.0.1") && !said.contains("postgres@"), "{said}");
        corre(&db, &c.lee("libros")).await;
        assert!(plan(&db, &[c.lee("libros")]).await.unwrap().about.contains("ya está al día"));
        // What only moves files has no risk to invent.
        let g = genesis(&db, None, &[c.lee("libros")], None, None).await.unwrap();
        assert!(g.risks.is_empty() && !g.needs_person && g.implies.iter().any(|x| x.contains("autores (2)")), "{g}");
        assert_eq!(g.id, genesis(&db, None, &[c.lee("libros")], None, None).await.unwrap().id);
    }
}
