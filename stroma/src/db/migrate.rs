use sha2::{Digest, Sha256};

use super::{Db, Dialect, Error, Query, query};
use crate::{Row, sql};

/// The migrations of one module, in order. Each one gets the next number, so two modules never fight over them.
///
/// ```
/// stroma::db::Migrations::new("tareas")
///     .step("tareas", "CREATE TABLE tareas (id {id}, titulo TEXT NOT NULL, hecha {bool} NOT NULL DEFAULT FALSE)")
///     .step("fecha", "ALTER TABLE tareas ADD COLUMN creada {int} NOT NULL DEFAULT 0");
/// ```
///
/// These words become the type of each database: `{id}`, `{int}`, `{bool}`, `{bytes}`, `{real}` and `{json}`.
#[derive(Debug, Clone)]
pub struct Migrations {
    module: &'static str,
    steps: Vec<(&'static str, &'static str, &'static str)>,
}

impl Migrations {
    /// `module` names them in the database, so it must not change.
    pub fn new(module: &'static str) -> Self {
        Self { module, steps: vec![] }
    }
    /// Adds the next one. Never edit one that already ran: add another.
    pub fn step(self, name: &'static str, up: &'static str) -> Self {
        self.step_for(name, up, up)
    }
    /// The next one, when each database needs its own SQL.
    pub fn step_for(mut self, name: &'static str, sqlite: &'static str, postgres: &'static str) -> Self {
        self.steps.push((name, sqlite, postgres));
        self
    }
    fn list(&self, d: Dialect) -> impl Iterator<Item = (i64, &'static str, String)> {
        self.steps.iter().zip(1..).map(move |((name, lite, pg), n)| (n, *name, query::words(if d == Dialect::Postgres { pg } else { lite }, d)))
    }
}

/// One line of `status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// The module that has it.
    pub module: &'static str,
    /// Its number inside the module.
    pub version: i64,
    /// Its name.
    pub name: &'static str,
    /// Whether this database has it.
    pub applied: bool,
}

/// Why the tables could not be brought up to date, as a sentence for who starts the program.
#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    /// The SQL of a migration that already ran was edited.
    #[error("La migración {version} de {module} ya corrió y su SQL cambió. Agrega otra en lugar de editarla.")]
    #[allow(missing_docs)]
    Changed { module: &'static str, version: i64 },
    /// It failed, and nothing of it was kept.
    #[error("Falló la migración {version} de {module}: {cause}")]
    #[allow(missing_docs)]
    Failed { module: &'static str, version: i64, cause: Error },
    /// The database did not answer.
    #[error(transparent)]
    Db(#[from] Error),
}

#[derive(Row)]
struct Applied {
    module: String,
    version: i64,
    checksum: String,
}

/// Holds other processes back until the transaction ends. SQLite already does.
async fn lock(tx: &Db) -> Result<(), Error> {
    if tx.dialect() == Dialect::Postgres {
        sql!("SELECT pg_advisory_xact_lock(7823604201)").exec(tx).await?;
    }
    Ok(())
}

async fn applied(db: &Db) -> Result<Vec<Applied>, Error> {
    db.tx(|tx| async move {
        lock(&tx).await?;
        sql!("CREATE TABLE IF NOT EXISTS stroma_migrations (module TEXT NOT NULL, version BIGINT NOT NULL, name TEXT NOT NULL, checksum TEXT NOT NULL, applied_at BIGINT NOT NULL, PRIMARY KEY (module, version))")
            .exec(&tx)
            .await?;
        sql!("SELECT module, version, checksum FROM stroma_migrations").all(&tx).await
    })
    .await
}

/// Runs what is missing, module by module in the given order, and says how many ran.
/// Each one is a transaction, and two processes that start together take turns.
pub async fn migrate(db: &Db, modules: &[Migrations]) -> Result<u64, MigrationError> {
    let done = applied(db).await?;
    let mut ran = 0;
    for m in modules {
        for (version, name, up) in m.list(db.dialect()) {
            let sum = crate::hex::encode(Sha256::digest(up.as_bytes()));
            if let Some(a) = done.iter().find(|a| a.module == m.module && a.version == version) {
                if a.checksum != sum {
                    return Err(MigrationError::Changed { module: m.module, version });
                }
                continue;
            }
            let module = m.module;
            let run = db.tx(|tx| async move {
                lock(&tx).await?;
                // Another process may have run it while this one waited...
                if sql!("SELECT count(*) FROM stroma_migrations WHERE module = {module} AND version = {version}").scalar::<i64>(&tx).await? > 0 {
                    return Ok(0);
                }
                query::script(&tx, up).await?;
                let now = tx.now();
                sql!("INSERT INTO stroma_migrations (module, version, name, checksum, applied_at) VALUES ({module}, {version}, {name}, {sum}, {now})")
                    .exec(&tx)
                    .await
            });
            ran += run.await.map_err(|cause| MigrationError::Failed { module, version, cause })?;
        }
    }
    Ok(ran)
}

/// Every migration of `modules`, and whether this database has it.
pub async fn status(db: &Db, modules: &[Migrations]) -> Result<Vec<Step>, Error> {
    let done = applied(db).await?;
    let has = |module, version| done.iter().any(|a| a.module == module && a.version == version);
    Ok(modules
        .iter()
        .flat_map(|m| m.list(db.dialect()).map(|(version, name, _)| Step { module: m.module, version, name, applied: has(m.module, version) }))
        .collect())
}

/// The same with a whole database. `db` speaks to another one.
pub(crate) async fn empty_database(db: &Db, name: &str) -> Result<(), Error> {
    assert!(name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') && name.len() < 64, "nombre de base no válido");
    Query::raw(format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)")).exec(db).await?;
    // `template1` may have somebody connected, and then nobody can copy it...
    Query::raw(format!("CREATE DATABASE {name} TEMPLATE template0")).exec(db).await?;
    Ok(())
}

/// Deletes `schema` with everything inside and creates it empty. For tests.
pub(crate) async fn empty_schema(db: &Db, schema: &str) -> Result<(), Error> {
    assert!(schema.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'), "nombre de esquema no válido");
    Query::raw(format!("DROP SCHEMA IF EXISTS {schema} CASCADE")).exec(db).await?;
    Query::raw(format!("CREATE SCHEMA {schema}")).exec(db).await?;
    Ok(())
}
