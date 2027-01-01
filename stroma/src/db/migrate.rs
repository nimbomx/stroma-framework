use serde::Serialize;
use sha2::{Digest, Sha256};

use super::files::{Genesis, Group, Item, Step as One, items};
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
///
/// When there are many, `stroma::migrations!` takes them from a folder, one file each, and then `stroma optimize group` and `stroma optimize genesis`
/// can join them.
#[derive(Debug, Clone)]
pub struct Migrations {
    pub(super) module: &'static str,
    pub(super) from: Source,
}

/// Where the migrations of a module are.
#[derive(Debug, Clone)]
pub(super) enum Source {
    /// Written in the code, or put together here.
    Code(Vec<Item>),
    /// In the files of a folder, which were read when it was compiled.
    Folder(Folder),
}

/// The folder of a module.
#[derive(Debug, Clone, Copy)]
pub(super) struct Folder {
    /// Where the project is, in the machine that compiled it.
    pub(super) project: &'static str,
    /// The folder, inside the project.
    pub(super) path: &'static str,
    /// The name and the text of each file.
    pub(super) files: &'static [(&'static str, &'static str)],
}

/// What identifies a piece of SQL.
pub(super) fn sum(sql: &str) -> String {
    crate::hex::encode(Sha256::digest(sql.as_bytes()))
}

impl Migrations {
    /// `module` names them in the database, so it must not change.
    pub fn new(module: &'static str) -> Self {
        Self::of(module, vec![])
    }
    pub(super) fn of(module: &'static str, all: Vec<Item>) -> Self {
        Self { module, from: Source::Code(all) }
    }
    /// What `stroma::migrations!` writes.
    #[doc(hidden)]
    pub fn in_folder(module: &'static str, project: &'static str, path: &'static str, files: &'static [(&'static str, &'static str)]) -> Self {
        Self { module, from: Source::Folder(Folder { project, path, files }) }
    }
    /// Adds the next one. Never edit one that already ran: add another.
    pub fn step(self, name: &'static str, up: &'static str) -> Self {
        self.step_for(name, up, up)
    }
    /// The next one, when each database needs its own SQL.
    #[track_caller]
    pub fn step_for(mut self, name: &'static str, sqlite: &'static str, postgres: &'static str) -> Self {
        let Source::Code(all) = &mut self.from else { panic!("las migraciones de {} están en archivos: agrega otro a su carpeta", self.module) };
        all.push(Item::One(One { number: format!("{:04}", all.len() + 1), name: name.into(), sqlite: sqlite.into(), postgres: postgres.into() }));
        self
    }
    pub(super) fn items(&self) -> Result<Vec<Item>, MigrationError> {
        match &self.from {
            Source::Code(all) => Ok(all.clone()),
            Source::Folder(f) => items(self.module, f.files.iter().map(|(n, t)| (n.to_string(), t.to_string()))).map_err(|why| self.bad(why)),
        }
    }
    pub(super) fn in_code(&self) -> bool {
        matches!(self.from, Source::Code(_))
    }
    pub(super) fn bad(&self, why: String) -> MigrationError {
        MigrationError::Files { module: self.module, why }
    }
}

/// One line of `status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// The module that has it.
    pub module: &'static str,
    /// Its place inside the module, from 1.
    pub version: i64,
    /// Its name.
    pub name: String,
    /// Whether this database has it.
    pub applied: bool,
}

/// Why the tables could not be brought up to date, as a sentence for who starts the program.
#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    /// The SQL of a migration that already ran was edited.
    #[error("La migración {version} de {module} ({name}) ya corrió y su SQL cambió. Agrega otra en lugar de editarla.")]
    #[allow(missing_docs)]
    Changed { module: &'static str, version: i64, name: String },
    /// The files of a folder do not make sense together. Nothing ran.
    #[error("Las migraciones de {module}: {why}")]
    #[allow(missing_docs)]
    Files { module: &'static str, why: String },
    /// It failed, and nothing of it was kept.
    #[error("Falló la migración {version} de {module} ({name}): {cause}")]
    #[allow(missing_docs)]
    Failed { module: &'static str, version: i64, name: String, cause: Error },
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

/// The same without creating anything.
async fn peek(db: &Db) -> Result<Vec<Applied>, Error> {
    let there = match db.dialect() {
        Dialect::Postgres => sql!("SELECT count(*) FROM pg_class WHERE oid = to_regclass('stroma_migrations')"),
        Dialect::Sqlite => sql!("SELECT count(*) FROM sqlite_master WHERE name = 'stroma_migrations'"),
    };
    if there.scalar::<i64>(db).await? == 0 {
        return Ok(vec![]);
    }
    sql!("SELECT module, version, checksum FROM stroma_migrations").all(db).await
}

/// What a migration is part of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Piece {
    /// Nothing: it goes alone.
    One,
    /// A group of `stroma optimize group`.
    Group,
    /// What `stroma optimize genesis` wrote for a new database.
    Genesis,
}

/// Some migrations in a row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Stretch {
    /// What they are.
    pub piece: Piece,
    /// The name of the migration or of the group.
    pub name: String,
    /// The number of the first one, as its file says it.
    pub from: String,
    /// The number of the last one.
    pub to: String,
    /// How many they are.
    pub of: usize,
    /// How many of them this database has.
    pub applied: usize,
}

/// Where a database is in the migrations of one module, and how it gets to the end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    /// The module.
    pub module: &'static str,
    /// Everything there is, in order.
    pub all: Vec<Stretch>,
    /// What `migrate` would run, in order. Each one is a transaction.
    pub next: Vec<Stretch>,
    /// How many the database has that this program does not know, because a newer one ran them.
    pub newer: usize,
    /// How many files are in its freezer, if it is at hand.
    pub frozen: usize,
    /// Why `migrate` would stop before touching anything.
    pub stuck: Option<String>,
}

/// One migration, as it runs in this database.
#[derive(Debug, Clone)]
struct Up {
    number: String,
    name: String,
    sum: String,
    /// Nothing, if it is only in the freezer.
    sql: Option<String>,
}

/// Some of them that are in one file. `from` and `to` are places, from 0.
struct Block {
    kind: Piece,
    name: String,
    from: usize,
    to: usize,
    /// What genesis has for this database, if it has something.
    body: Option<String>,
}

/// The migrations of a module, already compared with what the database says it ran.
struct Ready<'a> {
    of: &'a Migrations,
    ups: Vec<Up>,
    blocks: Vec<Block>,
    newer: usize,
}

/// Places in `Ready::ups`, and the block if it runs whole.
type Run<'a> = (usize, usize, Option<&'a Block>);

impl<'a> Ready<'a> {
    fn new(of: &'a Migrations, d: Dialect, done: &[Applied]) -> Result<Self, MigrationError> {
        let (mut ups, mut blocks): (Vec<Up>, Vec<Block>) = (vec![], vec![]);
        let one = |s: &One| {
            let sql = s.sql(d);
            Up { number: s.number.clone(), name: s.name.clone(), sum: sum(&sql), sql: Some(sql) }
        };
        for item in of.items()? {
            let from = ups.len();
            let (kind, name, body) = match item {
                Item::One(s) => {
                    ups.push(one(&s));
                    (Piece::One, s.name, None)
                }
                Item::Group(Group { name, steps }) => {
                    ups.extend(steps.iter().map(one));
                    (Piece::Group, name, None)
                }
                Item::Genesis(Genesis { steps, bodies }) => {
                    let d_sum = |s: &super::files::Frozen| s.sums[d as usize].clone();
                    ups.extend(steps.iter().map(|s| Up { number: s.number.clone(), name: s.name.clone(), sum: d_sum(s), sql: None }));
                    (Piece::Genesis, "genesis".into(), bodies[d as usize].clone())
                }
            };
            blocks.push(Block { kind, name, from, to: ups.len() - 1, body });
        }
        let mine = || done.iter().filter(|a| a.module == of.module);
        for (version, u) in (1..).zip(&ups) {
            if mine().any(|a| a.version == version && a.checksum != u.sum) {
                return Err(MigrationError::Changed { module: of.module, version, name: u.name.clone() });
            }
        }
        let newer = mine().filter(|a| a.version > ups.len() as i64).count();
        Ok(Self { of, ups, blocks, newer })
    }

    fn has(&self, done: &[Applied], i: usize) -> bool {
        done.iter().any(|a| a.module == self.of.module && a.version == i as i64 + 1)
    }

    /// The first thing that is missing from `at` on. A block runs whole only if nothing of it ran, and genesis only in a new database.
    fn next(&self, done: &[Applied], fresh: bool, at: usize) -> Option<Run<'_>> {
        let from = (at..self.ups.len()).find(|i| !self.has(done, *i))?;
        let whole = |b: &&Block| {
            b.from == from && b.to > from && (b.kind != Piece::Genesis || fresh && b.body.is_some()) && !(b.from..=b.to).any(|i| self.has(done, i))
        };
        Some(match self.blocks.iter().find(whole) {
            Some(b) => (from, b.to, Some(b)),
            None => (from, from, None),
        })
    }

    fn path(&self, done: &[Applied], fresh: bool) -> Vec<Run<'_>> {
        let (mut all, mut at) = (vec![], 0);
        while let Some(run) = self.next(done, fresh, at) {
            at = run.1 + 1;
            all.push(run);
        }
        all
    }

    /// Takes from the freezer what this database needs of genesis, one by one.
    fn thaw(&mut self, d: Dialect, done: &[Applied], fresh: bool) -> Result<(), MigrationError> {
        let needs: Vec<usize> = self.path(done, fresh).iter().filter(|(i, _, b)| b.is_none() && self.ups[*i].sql.is_none()).map(|r| r.0).collect();
        let Some((first, last)) = needs.first().zip(needs.last()) else { return Ok(()) };
        let Source::Folder(f) = &self.of.from else { return Ok(()) };
        let (first, last) = (self.ups[*first].number.clone(), self.ups[*last].number.clone());
        let why = |more: String| {
            self.of.bad(format!(
                "esta base no es nueva, así que no corre genesis: le faltan las originales de la {first} a la {last}, que están en {}/freezer, y {more}",
                f.path
            ))
        };
        let steps = f.frozen().map_err(why)?;
        for i in needs {
            let number = &self.ups[i].number;
            let Some(s) = steps.iter().find(|s| s.number == *number) else { return Err(why(format!("falta la {number}."))) };
            let sql = s.sql(d);
            if sum(&sql) != self.ups[i].sum {
                return Err(why(format!("la {number} cambió desde que se guardó.")));
            }
            self.ups[i].sql = Some(sql);
        }
        Ok(())
    }

    fn stretch(&self, done: &[Applied], (from, to, block): Run<'_>) -> Stretch {
        let (piece, name) = match block {
            Some(b) => (b.kind.clone(), b.name.clone()),
            None => (Piece::One, self.ups[from].name.clone()),
        };
        let applied = (from..=to).filter(|i| self.has(done, *i)).count();
        Stretch { piece, name, from: self.ups[from].number.clone(), to: self.ups[to].number.clone(), of: to - from + 1, applied }
    }
}

/// Nothing ran here yet and nobody else has tables, so genesis is for this one.
async fn is_fresh(db: &Db, done: &[Applied]) -> Result<bool, Error> {
    if !done.is_empty() {
        return Ok(false);
    }
    let others = match db.dialect() {
        Dialect::Postgres => sql!(
            "SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = current_schema() AND c.relkind IN ('r', 'p', 'v', 'm', 'f') AND c.relname <> 'stroma_migrations' AND NOT EXISTS (SELECT 1 FROM pg_depend d WHERE d.classid = 'pg_class'::regclass AND d.objid = c.oid AND d.deptype = 'e')"
        ),
        Dialect::Sqlite => {
            sql!("SELECT count(*) FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite~_%' ESCAPE '~' AND name <> 'stroma_migrations'")
        }
    };
    Ok(others.scalar::<i64>(db).await? == 0)
}

/// Runs what is missing, module by module in the given order, and says in how many parts.
/// Each part is a transaction, and two processes that start together take turns.
///
/// Before the first one it compares what the database ran with `modules`, and stops if they differ. A new database runs genesis instead of
/// the migrations that it joins. One that ran nothing of a group runs it whole, and one that was halfway ends with its migrations.
pub async fn migrate(db: &Db, modules: &[Migrations]) -> Result<u64, MigrationError> {
    let d = db.dialect();
    let mut done = applied(db).await?;
    let fresh = is_fresh(db, &done).await?;
    let mut all = vec![];
    for m in modules {
        let mut r = Ready::new(m, d, &done)?;
        r.thaw(d, &done, fresh)?;
        all.push(r);
    }
    let mut ran = 0;
    for m in &mut all {
        let module = m.of.module;
        let mut at = 0;
        while let Some((from, to, block)) = m.next(&done, fresh, at) {
            let ups = &m.ups[from..=to];
            let parts: Vec<&str> = match block.and_then(|b| b.body.as_deref()) {
                Some(body) => vec![body],
                None => ups.iter().filter_map(|u| u.sql.as_deref()).collect(),
            };
            let (first, last) = (from as i64 + 1, to as i64 + 1);
            let run = db.tx(|tx| async move {
                lock(&tx).await?;
                // Another process may have run it while this one waited...
                let others = sql!("SELECT count(*) FROM stroma_migrations WHERE module = {module} AND version >= {first} AND version <= {last}");
                if others.scalar::<i64>(&tx).await? > 0 {
                    return Ok(false);
                }
                for (i, part) in parts.iter().enumerate() {
                    // What one leaves for its end is checked before the next, as if each one had its own transaction...
                    if i > 0 && d == Dialect::Postgres {
                        sql!("SET CONSTRAINTS ALL IMMEDIATE").exec(&tx).await?;
                    }
                    query::script(&tx, part.to_string()).await?;
                }
                let now = tx.now();
                for (version, u) in (first..).zip(ups) {
                    sql!("INSERT INTO stroma_migrations (module, version, name, checksum, applied_at) VALUES ({module}, {version}, {u.name}, {u.sum}, {now})")
                        .exec(&tx)
                        .await?;
                }
                Ok(true)
            });
            let name = block.map_or(&m.ups[from].name, |b| &b.name).clone();
            if run.await.map_err(|cause| MigrationError::Failed { module, version: first, name, cause })? {
                ran += 1;
                at = to + 1;
            } else {
                done = applied(db).await?;
                m.thaw(d, &done, fresh)?;
            }
        }
    }
    Ok(ran)
}

/// Every migration of `modules`, also those inside of genesis and of groups, and whether this database has it.
pub async fn status(db: &Db, modules: &[Migrations]) -> Result<Vec<Step>, MigrationError> {
    let done = peek(db).await?;
    let mut all = vec![];
    for m in modules {
        let r = Ready::new(m, db.dialect(), &done)?;
        all.extend(r.ups.iter().enumerate().map(|(i, u)| Step { module: m.module, version: i as i64 + 1, name: u.name.clone(), applied: r.has(&done, i) }));
    }
    Ok(all)
}

/// Where this database is, and what `migrate` would run. It fails like `migrate` if what the database ran and `modules` differ.
/// It changes nothing.
pub async fn places(db: &Db, modules: &[Migrations]) -> Result<Vec<Place>, MigrationError> {
    Ok(upcoming(db, modules).await?.0)
}

/// One thing that `migrate` would run, with its SQL.
pub(super) struct Coming {
    pub(super) module: &'static str,
    pub(super) stretch: Stretch,
    /// The name and the SQL of each migration. Genesis has only one.
    pub(super) texts: Vec<(String, String)>,
}

/// Where the database is, what would run, and whether it is a new one.
pub(super) async fn upcoming(db: &Db, modules: &[Migrations]) -> Result<(Vec<Place>, Vec<Coming>, bool), MigrationError> {
    let d = db.dialect();
    let done = peek(db).await?;
    let fresh = is_fresh(db, &done).await?;
    let (mut all, mut coming) = (vec![], vec![]);
    for m in modules {
        let mut r = Ready::new(m, d, &done)?;
        let stuck = match r.thaw(d, &done, fresh) {
            Ok(()) => None,
            Err(MigrationError::Files { why, .. }) => Some(why),
            Err(e) => return Err(e),
        };
        let frozen = match &m.from {
            Source::Folder(f) => super::files::read(&f.here().join("freezer")).map_or(0, |f| f.len()),
            Source::Code(_) => 0,
        };
        let mut next = vec![];
        for (from, to, block) in r.path(&done, fresh) {
            let stretch = r.stretch(&done, (from, to, block));
            let texts = match block.and_then(|b| b.body.clone()) {
                Some(body) => vec![("genesis".to_string(), body)],
                None => r.ups[from..=to].iter().filter_map(|u| Some((format!("{} {}", u.number, u.name), u.sql.clone()?))).collect(),
            };
            next.push(stretch.clone());
            coming.push(Coming { module: m.module, stretch, texts });
        }
        let whole = r.blocks.iter().map(|b| r.stretch(&done, (b.from, b.to, Some(b)))).collect();
        all.push(Place { module: m.module, all: whole, next, newer: r.newer, frozen, stuck });
    }
    Ok((all, coming, fresh))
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
