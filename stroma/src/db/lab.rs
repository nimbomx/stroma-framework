//! Databases made to try what joins migrations, and compared thing by thing.
//!
//! Genesis has the tables as they ended and the rows that the migrations leave in an empty database. A group has the same SQL as its
//! migrations, so it also works where there is data. Both have to leave exactly the same as running them one by one.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use tokio::time::{Instant, sleep};
use tokio_postgres::config::Host;

use super::files::{Genesis, Group, Item, Step, freeze};
use super::pool::Pg;
use super::{Db, Dialect, Error, JoinError, Link, Migrations, Options, Query, migrate};
use crate::sql;

const UTC: jiff::tz::Offset = jiff::tz::Offset::UTC;

pub(super) fn no<T>(why: impl Into<String>) -> Result<T, JoinError> {
    Err(JoinError::No(why.into()))
}

/// What is tried: `steps` of `module`, after everything of `before`. `db` only says which server to use.
pub(super) struct Trial<'a> {
    pub(super) db: &'a Db,
    pub(super) before: &'a [Migrations],
    pub(super) module: &'static str,
    pub(super) steps: &'a [Step],
}

impl Trial<'_> {
    fn with(&self, items: Vec<Item>) -> Vec<Migrations> {
        self.before.iter().cloned().chain([Migrations::of(self.module, items)]).collect()
    }
    fn one_by_one(&self) -> Vec<Migrations> {
        self.with(self.steps.iter().cloned().map(Item::One).collect())
    }

    /// The SQL of genesis, already tried, and the roles that were created in the server on the way.
    pub(super) async fn genesis(&self) -> Result<(String, Vec<String>), JoinError> {
        let (lab, d) = (Lab::new(self.db).await?, self.db.dialect());
        lab.reject(self.steps, d)?;
        let all = self.one_by_one();
        let room = lab.room().await?;
        let first = async {
            migrate(&room.db, self.before).await?;
            let start = lab.look(&room, false).await?;
            migrate(&room.db, &all).await?;
            Ok::<_, JoinError>((start, lab.look(&room, false).await?, lab.look(&room, true).await?))
        };
        let (start, end, full) = room.end(first).await?;
        // What depends on the hour or on chance is what changes between two times...
        let again = lab.ran(&all, Instant::now()).await?;
        let loose = loose(&full, &again, self.module)?;
        let body = lab.fresh(&start, &end, &loose, self.steps, d)?;
        let mut bodies = [None, None];
        bodies[d as usize] = Some(body.clone());
        let joined = self.with(vec![Item::Genesis(Genesis { steps: self.steps.iter().map(freeze).collect(), bodies })]);
        let a = lab.ran(&joined, Instant::now()).await?;
        same(&full, &a, &loose, self.module)?;
        if !loose.is_empty() {
            let b = lab.ran(&joined, Instant::now()).await?;
            by_itself(&full, &a, &b, &loose)?;
        }
        Ok((body, lab.roles().await?))
    }

    /// Tries the last `of` as a group.
    pub(super) async fn group(&self, of: usize) -> Result<Vec<String>, JoinError> {
        let lab = Lab::new(self.db).await?;
        lab.reject(self.steps, self.db.dialect())?;
        let full = lab.ran(&self.one_by_one(), Instant::now()).await?;
        let again = lab.ran(&self.one_by_one(), Instant::now()).await?;
        let (first, last) = self.steps.split_at(self.steps.len() - of);
        let group = Item::Group(Group { name: "grupo".into(), steps: last.to_vec() });
        let joined = lab.ran(&self.with(first.iter().cloned().map(Item::One).chain([group]).collect()), Instant::now()).await?;
        same(&full, &joined, &loose(&full, &again, self.module)?, self.module)?;
        lab.roles().await
    }
}

/// One thing of a database: a table, an index, a permission, or the rows of a table.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Thing {
    kind: String,
    name: String,
    body: String,
}

impl Thing {
    fn is_data(&self) -> bool {
        self.kind == "TABLE DATA"
    }
    fn is(&self, other: &Self) -> bool {
        self.kind == other.kind && self.name == other.name
    }
}

/// An `INSERT` of one row.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    table: String,
    columns: Vec<String>,
    /// What goes before the values, such as `VALUES`.
    how: String,
    values: Vec<String>,
}

impl Row {
    fn read(s: &str) -> Option<Self> {
        let rest = s.trim().strip_prefix("INSERT INTO ")?;
        let (open, close) = parens(rest)?;
        let after = &rest[close + 1..];
        let (o, c) = parens(after)?;
        let cells = |s: &str| split(s, ',').iter().map(|x| x.trim().to_string()).collect();
        Some(Self { table: rest[..open].trim().into(), columns: cells(&rest[open + 1..close]), how: after[..o].trim().into(), values: cells(&after[o + 1..c]) })
    }
    /// Without the columns in `skip`, so that their `DEFAULT` decides.
    fn write(&self, skip: impl Fn(usize) -> bool) -> String {
        let pick = |v: &[String]| v.iter().enumerate().filter(|(i, _)| !skip(*i)).map(|(_, x)| x.as_str()).collect::<Vec<_>>().join(", ");
        let columns = pick(&self.columns);
        if columns.is_empty() {
            format!("INSERT INTO {} DEFAULT VALUES;", self.table)
        } else {
            format!("INSERT INTO {} ({columns}) {} ({});", self.table, self.how, pick(&self.values))
        }
    }
}

fn rows(t: &Thing) -> Option<Vec<Row>> {
    split(&t.body, ';').iter().filter(|s| !s.trim().is_empty()).map(|s| Row::read(s)).collect()
}

/// The cells that are never the same: table, row and column.
type Loose = HashSet<(String, usize, usize)>;

fn loose(a: &[Thing], b: &[Thing], module: &str) -> Result<Loose, JoinError> {
    let mut all = HashSet::new();
    for t in a.iter().filter(|t| t.is_data()) {
        let Some(u) = b.iter().find(|u| u.is(t)) else { return no(changes(module, &t.name)) };
        if t.body == u.body {
            continue;
        }
        let (Some(x), Some(y)) = (rows(t), rows(u)) else { return no(changes(module, &t.name)) };
        if x.len() != y.len() {
            return no(changes(module, &t.name));
        }
        for (i, (r, s)) in x.iter().zip(&y).enumerate() {
            for (j, _) in r.values.iter().zip(&s.values).enumerate().filter(|(_, (v, w))| v != w) {
                all.insert((t.name.clone(), i, j));
            }
        }
    }
    Ok(all)
}

fn changes(module: &str, table: &str) -> String {
    format!("Las migraciones de {module} no dejan siempre las mismas filas en {table}, así que no se pueden juntar.")
}

fn same(a: &[Thing], b: &[Thing], loose: &Loose, module: &str) -> Result<(), JoinError> {
    let differs = |t: &Thing, more: &str| {
        let what = if t.is_data() { format!("las filas de {}", t.name) } else { format!("{} {}", t.kind, t.name) };
        no(format!("El resultado de juntarlas no es idéntico al de correr una por una, así que no se escribió. En {module} cambia {what}{more}."))
    };
    for t in a {
        match b.iter().find(|u| u.is(t) && (u.body == t.body || t.is_data())) {
            None if b.iter().any(|u| u.is(t)) => return differs(t, ""),
            None => return differs(t, ", que falta"),
            Some(u) if u.body == t.body => {}
            Some(u) => {
                let (Some(x), Some(y)) = (rows(t), rows(u)) else { return differs(t, "") };
                let fits = |i: usize, r: &Row, s: &Row| {
                    r.columns == s.columns && r.values.iter().zip(&s.values).enumerate().all(|(j, (v, w))| v == w || loose.contains(&(t.name.clone(), i, j)))
                };
                if x.len() != y.len() || !x.iter().zip(&y).enumerate().all(|(i, (r, s))| fits(i, r, s)) {
                    return differs(t, "");
                }
            }
        }
    }
    match b.iter().find(|t| !a.iter().any(|u| u.is(t))) {
        Some(t) => differs(t, ", que sobra"),
        None => Ok(()),
    }
}

/// The cells that were left to their `DEFAULT` have to get what the steps put there: another one each time, and of the same kind.
fn by_itself(steps: &[Thing], a: &[Thing], b: &[Thing], loose: &Loose) -> Result<(), JoinError> {
    let read = |all: &[Thing]| all.iter().filter(|t| t.is_data()).filter_map(|t| Some((t.name.clone(), rows(t)?))).collect::<HashMap<_, _>>();
    let (s, x, y) = (read(steps), read(a), read(b));
    for (table, i, j) in loose {
        let cell = |all: &HashMap<String, Vec<Row>>| all.get(table).and_then(|r| r.get(*i)?.values.get(*j).cloned());
        let fine = match (cell(&s), cell(&x), cell(&y)) {
            (Some(s), Some(x), Some(y)) => x != y && alike(&s, &x),
            _ => false,
        };
        if !fine {
            let column = s.get(table).and_then(|r| r.get(*i)?.columns.get(*j).cloned()).unwrap_or_default();
            let column = column.trim_matches('"');
            return no(format!(
                "Una migración pone en {table}.{column} un valor distinto en cada instalación, y en genesis sería el mismo para todas. Dale ese valor con un DEFAULT, o ponlo al arrancar."
            ));
        }
    }
    Ok(())
}

/// Two moments that are close, or two texts of the same size.
fn alike(a: &str, b: &str) -> bool {
    let bare = |s: &str| s.trim_matches('\'').to_string();
    let (a, b) = (bare(a), bare(b));
    let moment = |s: &str| {
        let zoned = s.replacen(' ', "T", 1).parse::<jiff::Timestamp>().ok();
        zoned.or_else(|| UTC.to_timestamp(s.parse::<jiff::civil::DateTime>().ok()?).ok()).map(|t| t.as_second() as f64).or_else(|| s.parse().ok())
    };
    match (moment(&a), moment(&b)) {
        // An hour in seconds, or in milliseconds if the number is that big...
        (Some(x), Some(y)) => (x - y).abs() <= if x.abs() > 1e11 { 3.6e6 } else { 3600.0 },
        (None, None) => a.len() == b.len(),
        _ => false,
    }
}

/// Where things are tried. Each room is a database of its own.
struct Lab {
    /// The server, with PostgreSQL.
    server: Option<Server>,
    /// What the schema is called when it is read. Nobody writes it, so it can be taken out.
    mark: String,
}

struct Server {
    db: Db,
    schema: String,
    roles: HashSet<String>,
}

struct Room {
    db: Db,
    name: String,
    server: Option<Db>,
}

impl Room {
    /// Deletes the database once `f` ends, well or not.
    async fn end<T>(&self, f: impl Future<Output = Result<T, JoinError>>) -> Result<T, JoinError> {
        let r = f.await;
        self.db.close().await;
        if let Some(s) = &self.server {
            let gone = Query::raw(format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", self.name)).exec(s).await;
            if r.is_ok() {
                gone?;
            }
        }
        r
    }
}

/// How the databases that it makes begin, and the schema while it is read.
const ROOM: &str = "stroma_prueba_";

impl Lab {
    async fn new(db: &Db) -> Result<Self, JoinError> {
        let mark = format!("{ROOM}{}", crate::hex::encode(rand::random::<[u8; 8]>()));
        let server = if db.dialect() == Dialect::Postgres {
            let schema: Option<String> = sql!("SELECT current_schema()::text").scalar(db).await?;
            let roles = names(db).await?;
            Some(Server { db: db.clone(), schema: schema.unwrap_or_else(|| "public".into()), roles })
        } else {
            None
        };
        Ok(Self { server, mark })
    }

    /// Says no to what reaches beyond the database.
    fn reject(&self, steps: &[Step], d: Dialect) -> Result<(), JoinError> {
        for u in steps {
            let s = bare(&u.sql(d));
            if let Some(w) = ["alter system", "alter database", "create database", "drop database", "tablespace "].iter().find(|w| s.contains(*w)) {
                return no(format!(
                    "La migración {} cambia el servidor entero (`{}`), así que no se puede probar aparte ni juntar.",
                    u.number,
                    w.trim().to_uppercase()
                ));
            }
        }
        Ok(())
    }

    async fn room(&self) -> Result<Room, JoinError> {
        let Some(s) = &self.server else { return Ok(Room { db: Db::memory().await, name: String::new(), server: None }) };
        let name = format!("{ROOM}{}", crate::hex::encode(rand::random::<[u8; 8]>()));
        if let Err(e) = Query::raw(format!("CREATE DATABASE {name} TEMPLATE template0")).exec(&s.db).await {
            return no(format!(
                "Para comprobarlo hace falta crear una base de prueba, y no se pudo: {e}. Córrelo en tu máquina, con un usuario que pueda crear bases."
            ));
        }
        let Link::Pg(pg) = &s.db.link else { return no("Esto no se hace dentro de una transacción.") };
        let o = Options { size: 2, ..Options::default() };
        let open = async {
            let db = Db::on(Link::Pg(Pg::with(Arc::new(pg.itself().0.at(&name)), &o).await?));
            Query::raw(format!("CREATE SCHEMA IF NOT EXISTS {}", quoted(&s.schema))).exec(&db).await?;
            Ok::<_, Error>(db)
        };
        match open.await {
            Ok(db) => Ok(Room { db, name, server: Some(s.db.clone()) }),
            Err(e) => {
                let _ = Query::raw(format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)")).exec(&s.db).await;
                Err(e.into())
            }
        }
    }

    /// What `modules` leave in a new database, more than a second after `since`.
    async fn ran(&self, modules: &[Migrations], since: Instant) -> Result<Vec<Thing>, JoinError> {
        sleep(Duration::from_millis(1100).saturating_sub(since.elapsed())).await;
        let room = self.room().await?;
        let f = async {
            migrate(&room.db, modules).await?;
            self.look(&room, true).await
        };
        room.end(f).await
    }

    /// Everything that a room has. `whole` also says who owns each thing.
    async fn look(&self, room: &Room, whole: bool) -> Result<Vec<Thing>, JoinError> {
        let Some(s) = &self.server else { return sqlite(&room.db).await };
        // With a name that nobody else uses, each mention of it is one that PostgreSQL added. What a function says as text stays as it is...
        let (real, mark) = (quoted(&s.schema), &self.mark);
        Query::raw(format!("ALTER SCHEMA {real} RENAME TO {mark}")).exec(&room.db).await?;
        let out = dump(&room.db, &room.name, whole).await;
        Query::raw(format!("ALTER SCHEMA {mark} RENAME TO {real}")).exec(&room.db).await?;
        Ok(things(&out?, mark))
    }

    /// The SQL for a new database: what there is at the end and was not at the start.
    fn fresh(&self, start: &[Thing], end: &[Thing], loose: &Loose, steps: &[Step], d: Dialect) -> Result<String, JoinError> {
        let today = UTC.to_datetime(jiff::Timestamp::now()).date();
        let texts: Vec<String> = steps.iter().map(|s| s.sql(d)).collect();
        let dated = texts.iter().any(|t| ["current_date", "'now'", "'today'", "::date", "date_trunc", "date("].iter().any(|w| bare(t).contains(w)));
        let days = [today.yesterday(), Ok(today), today.tomorrow()].map(|d| d.map(|d| format!("'{d}")).unwrap_or_default());
        let mut out = vec![];
        for s in start {
            if !end.iter().any(|e| e.is(s) && (e.body == s.body || e.kind == "ACL")) {
                return no(format!(
                    "Las migraciones cambian {} {}, que es de otro módulo, así que genesis no alcanza. Agrúpalas con `stroma optimize group`.",
                    s.kind, s.name
                ));
            }
        }
        for t in end {
            let old = start.iter().find(|s| s.is(t));
            if old.is_some_and(|s| s.body == t.body) || t.kind == "COMMENT" && t.name.starts_with("EXTENSION ") {
                continue;
            }
            let body = match old {
                Some(s) => permissions(&s.body, &t.body).ok_or_else(|| JoinError::No(format!("No se pudo juntar el permiso de {}.", t.name)))?,
                None if t.is_data() => {
                    let Some(all) = rows(t) else { return no(format!("No se pudieron leer las filas de {}.", t.name)) };
                    let of_today =
                        |v: &str| days.iter().any(|d| v.strip_prefix(d.as_str()).is_some_and(|rest| rest.starts_with('\'') || rest.starts_with(" 00:00:00")));
                    let frozen = |(i, r): (usize, &Row)| r.values.iter().enumerate().any(|(j, v)| of_today(v) && !loose.contains(&(t.name.clone(), i, j)));
                    if dated && all.iter().enumerate().any(frozen) {
                        return no(format!(
                            "Una migración guarda la fecha de hoy en {}, y en genesis sería siempre la misma. Dale ese valor al arrancar.",
                            t.name
                        ));
                    }
                    let line = |(i, r): (usize, &Row)| r.write(|j| loose.contains(&(t.name.clone(), i, j)));
                    all.iter().enumerate().map(line).collect::<Vec<_>>().join("\n")
                }
                None => t.body.clone(),
            };
            if !body.trim().is_empty() {
                out.push(body);
            }
        }
        let Some(s) = &self.server else {
            // A row may come before the one that it names...
            return Ok(format!("PRAGMA defer_foreign_keys = ON;\n\n{}", out.join("\n\n")));
        };
        let mut head = vec!["SET LOCAL check_function_bodies = false;".to_string()];
        head.extend(texts.iter().flat_map(|t| split(t, ';')).filter(|x| of_roles(x)).map(|x| format!("{};", x.trim())));
        head.extend(out);
        Ok(head.join("\n\n").replace(&self.mark, &quoted(&s.schema)))
    }

    async fn roles(&self) -> Result<Vec<String>, JoinError> {
        let Some(s) = &self.server else { return Ok(vec![]) };
        let mut new: Vec<String> = names(&s.db).await?.difference(&s.roles).cloned().collect();
        new.sort();
        Ok(new)
    }
}

async fn names(db: &Db) -> Result<HashSet<String>, Error> {
    Ok(sql!("SELECT rolname::text FROM pg_roles").all::<(String,)>(db).await?.into_iter().map(|(n,)| n).collect())
}

fn quoted(name: &str) -> String {
    let simple = name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') && !name.starts_with(|c: char| c.is_ascii_digit());
    if simple { name.into() } else { format!("\"{}\"", name.replace('"', "\"\"")) }
}

/// The lines that take a permission from `old` to `new`.
fn permissions(old: &str, new: &str) -> Option<String> {
    let lost = old.lines().filter(|l| !new.lines().any(|n| n == *l));
    let undo = lost.map(|l| {
        let l = l.strip_prefix("GRANT ")?;
        let (what, who) = l.rsplit_once(" TO ")?;
        Some(format!("REVOKE {what} FROM {who}"))
    });
    let more = new.lines().filter(|n| !old.lines().any(|l| l == *n)).map(|l| Some(l.to_string()));
    Some(undo.chain(more).collect::<Option<Vec<_>>>()?.join("\n"))
}

/// A statement about roles, which belong to the server and are in no copy of the database.
fn of_roles(s: &str) -> bool {
    let s = bare(s);
    let s = s.trim();
    let about = ["create role", "alter role", "drop role", "create group", "create user ", "alter user ", "drop user "];
    let member = (s.starts_with("grant ") || s.starts_with("revoke ")) && !s.contains(" on ");
    member || about.iter().any(|w| s.contains(w)) && !s.contains("user mapping")
}

/// What `pg_dump` says of the database `name`.
async fn dump(db: &Db, name: &str, whole: bool) -> Result<String, JoinError> {
    let Link::Pg(pg) = &db.link else { return no("Esto solo funciona con PostgreSQL.") };
    let maker = pg.itself().0;
    let mut c = std::process::Command::new("pg_dump");
    c.args(["--column-inserts", "--encoding=UTF8", "--exclude-table=*.stroma_migrations", "--no-password"]);
    if !whole {
        c.arg("--no-owner");
    }
    let to = &maker.to;
    // Never as arguments: anybody in the machine can read those...
    c.env("PGDATABASE", name).env_remove("PGOPTIONS").env_remove("PGSERVICE");
    match to.get_hosts().first() {
        Some(Host::Tcp(h)) => c.env("PGHOST", h),
        #[cfg(unix)]
        Some(Host::Unix(p)) => c.env("PGHOST", p),
        _ => &mut c,
    };
    if let Some(p) = to.get_ports().first() {
        c.env("PGPORT", p.to_string());
    }
    if let Some(u) = to.get_user() {
        c.env("PGUSER", u);
    }
    if let Some(p) = to.get_password() {
        c.env("PGPASSWORD", String::from_utf8_lossy(p).as_ref());
    }
    for (k, v) in ["PGSSLMODE", "PGSSLROOTCERT"].into_iter().zip(&maker.ssl) {
        if let Some(v) = v {
            c.env(k, v);
        }
    }
    let out = tokio::task::spawn_blocking(move || c.output()).await.map_err(|e| JoinError::No(e.to_string()))?;
    match out {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => no("Falta pg_dump. Viene con PostgreSQL: instala postgresql-client, o libpq en una Mac."),
        Err(e) => no(format!("No se pudo usar pg_dump: {e}")),
        Ok(o) if !o.status.success() => no(format!("pg_dump no pudo leer la base de prueba: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Ok(o) => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
    }
}

/// Takes apart what `pg_dump` wrote, and takes the schema out of every name.
fn things(text: &str, mark: &str) -> Vec<Thing> {
    let lines: Vec<&str> = text.lines().collect();
    let head = |i: usize| {
        let l = lines.get(i + 1).filter(|_| lines[i] == "--" && lines.get(i + 2) == Some(&"--"))?;
        let l = l.strip_prefix("-- Data for ").or_else(|| l.strip_prefix("-- "))?.strip_prefix("Name: ")?;
        let (name, rest) = l.split_once("; Type: ")?;
        Some((name.to_string(), rest.split(';').next()?.to_string()))
    };
    let mut all: Vec<Thing> = vec![];
    let mut i = 0;
    while i < lines.len() {
        if let Some((name, kind)) = head(i) {
            all.push(Thing { kind, name, body: String::new() });
            i += 3;
            continue;
        }
        if let Some(t) = all.last_mut() {
            let noise =
                lines[i].starts_with("SET default_table") || lines[i].starts_with("-- PostgreSQL database dump") || lines[i].starts_with("\\unrestrict ");
            if !noise {
                t.body += lines[i];
                t.body.push('\n');
            }
        }
        i += 1;
    }
    for t in &mut all {
        t.body = t.body.replace(&format!(" WITH SCHEMA {mark}"), "").replace(&format!("{mark}."), "").trim_end_matches(['\n', '-']).trim().to_string();
        t.name = t.name.replace(&format!("{mark}."), "");
    }
    // A counter that nobody used says nothing...
    all.retain(|t| !(t.body.is_empty() || t.kind == "SCHEMA" && t.name == mark || t.kind == "SEQUENCE SET" && t.body.ends_with(", 1, false);")));
    all
}

/// The same with SQLite, which keeps the SQL of each thing.
async fn sqlite(db: &Db) -> Result<Vec<Thing>, JoinError> {
    let q = sql!(
        "SELECT m.type, m.name, m.sql FROM sqlite_master m LEFT JOIN pragma_table_list l ON l.schema = 'main' AND l.name = m.name WHERE m.sql IS NOT NULL AND m.name NOT LIKE 'sqlite~_%' ESCAPE '~' AND m.name <> 'stroma_migrations' AND coalesce(l.type, '') <> 'shadow' ORDER BY m.rowid"
    );
    let all: Vec<(String, String, String)> = q.all(db).await?;
    let has_counter: i64 = sql!("SELECT count(*) FROM sqlite_master WHERE name = 'sqlite_sequence'").scalar(db).await?;
    let (mut tables, mut data, mut rest) = (vec![], vec![], vec![]);
    for (kind, name, body) in all {
        let virtual_ = kind == "table" && bare(&body).trim_start().starts_with("create virtual");
        let t = Thing { kind: kind.to_uppercase(), name: name.clone(), body: format!("{};", body.trim_end()) };
        if kind != "table" {
            rest.push(t);
            continue;
        }
        let id = format!("\"{}\"", name.replace('"', "\"\""));
        if virtual_ {
            if Query::raw(format!("SELECT count(*) FROM {id}")).scalar::<i64>(db).await? > 0 {
                return no(format!("Las migraciones guardan filas en {name}, que es una tabla virtual, y genesis no puede con eso."));
            }
            tables.push(t);
            continue;
        }
        tables.push(t);
        let columns: Vec<(String,)> = sql!("SELECT name FROM pragma_table_xinfo({name}) WHERE hidden = 0 ORDER BY cid").all(db).await?;
        let columns: Vec<String> = columns.iter().map(|(c,)| format!("\"{}\"", c.replace('"', "\"\""))).collect();
        let text = |s: &str| format!("'{}'", s.replace('\'', "''"));
        let values = columns.iter().map(|c| format!("quote({c})")).collect::<Vec<_>>().join(" || ', ' || ");
        let start = text(&format!("INSERT INTO {id} ({}) VALUES (", columns.join(", ")));
        let lines: Vec<(String,)> = Query::raw(format!("SELECT {start} || {values} || ');' FROM {id}")).all(db).await?;
        if !lines.is_empty() {
            data.push(Thing { kind: "TABLE DATA".into(), name: name.clone(), body: lines.into_iter().map(|(l,)| l).collect::<Vec<_>>().join("\n") });
        }
        if has_counter > 0
            && let Some(n) = sql!("SELECT seq FROM sqlite_sequence WHERE name = {name}").scalar_opt::<i64>(db).await?
        {
            let t = text(&name);
            let body = format!("DELETE FROM sqlite_sequence WHERE name = {t};\nINSERT INTO sqlite_sequence (name, seq) VALUES ({t}, {n});");
            data.push(Thing { kind: "SEQUENCE SET".into(), name, body });
        }
    }
    let version: i64 = sql!("PRAGMA user_version").scalar(db).await?;
    if version != 0 {
        rest.push(Thing { kind: "PRAGMA".into(), name: "user_version".into(), body: format!("PRAGMA user_version = {version};") });
    }
    Ok(tables.into_iter().chain(data).chain(rest).collect())
}

/// In lower case, with its spaces in order and without comments, to look for words.
pub(super) fn bare(sql: &str) -> String {
    let mut out = String::new();
    for l in sql.lines() {
        out += l.split("--").next().unwrap_or("");
        out.push(' ');
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Where the first parentheses open and close.
fn parens(s: &str) -> Option<(usize, usize)> {
    let (mut open, mut deep) = (None, 0);
    for (i, c) in outside(s) {
        match c {
            '(' => {
                open.get_or_insert(i);
                deep += 1;
            }
            ')' => {
                deep -= 1;
                if deep == 0 {
                    return Some((open?, i));
                }
            }
            _ => {}
        }
    }
    None
}

/// Cuts at each `by` that is not inside a text, a name, a comment or parentheses.
pub(super) fn split(s: &str, by: char) -> Vec<String> {
    let (mut out, mut from, mut deep) = (vec![], 0, 0);
    for (i, c) in outside(s) {
        match c {
            '(' => deep += 1,
            ')' => deep -= 1,
            c if c == by && deep == 0 => {
                out.push(s[from..i].to_string());
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(s[from..].to_string());
    out
}

/// The characters that are outside of texts, quoted names and comments, with their place.
fn outside(s: &str) -> Vec<(usize, char)> {
    let (mut out, mut i) = (vec![], 0);
    while let Some(c) = s[i..].chars().next() {
        let rest = &s[i..];
        let skip = match c {
            '\'' | '"' => {
                let escapes = c == '\'' && s[..i].ends_with(['E', 'e']);
                let mut chars = rest.char_indices().skip(1);
                loop {
                    match chars.next() {
                        Some((_, '\\')) if escapes => drop(chars.next()),
                        // A doubled quote opens the next text right away, which is the same...
                        Some((j, x)) if x == c => break j + 1,
                        Some(_) => {}
                        None => break rest.len(),
                    }
                }
            }
            '-' if rest.starts_with("--") => rest.find('\n').unwrap_or(rest.len()),
            '/' if rest.starts_with("/*") => rest.find("*/").map_or(rest.len(), |j| j + 2),
            '$' => match rest[1..].find('$') {
                Some(j) if rest[1..=j].chars().all(|x| x.is_alphanumeric() || x == '_') && !rest[1..].starts_with(|x: char| x.is_ascii_digit()) => {
                    let tag = &rest[..j + 2];
                    rest[tag.len()..].find(tag).map_or(rest.len(), |k| k + 2 * tag.len())
                }
                _ => 1,
            },
            _ => {
                out.push((i, c));
                c.len_utf8()
            }
        };
        i += skip;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corta_donde_debe() {
        assert_eq!(split("a; 'b;''c'; $x$ d; $x$; \"e;\" -- f;\n; g /* ; */", ';').len(), 5);
        let r = Row::read("INSERT INTO t (a, \"b,c\") OVERRIDING SYSTEM VALUE VALUES (1, 'x, (''y')").unwrap();
        assert_eq!((r.columns.len(), r.values[1].as_str(), r.how.as_str()), (2, "'x, (''y'", "OVERRIDING SYSTEM VALUE VALUES"));
        assert_eq!(r.write(|i| i == 1), "INSERT INTO t (a) OVERRIDING SYSTEM VALUE VALUES (1);");
        assert_eq!(r.write(|_| true), "INSERT INTO t DEFAULT VALUES;");
    }

    #[test]
    fn distingue_los_roles() {
        for s in ["CREATE ROLE a NOLOGIN", "GRANT a TO b", "DO $$ BEGIN\n CREATE ROLE a; END $$"] {
            assert!(of_roles(s), "{s}");
        }
        for s in ["GRANT SELECT ON t TO a", "CREATE TABLE user_role (id int)", "-- CREATE ROLE\nSELECT 1", "CREATE USER MAPPING FOR a SERVER s"] {
            assert!(!of_roles(s), "{s}");
        }
    }

    #[test]
    fn distingue_un_momento_de_otro() {
        assert!(alike("'2027-01-01 00:00:00.5+00'", "'2027-01-01 00:00:02+00'"));
        assert!(!alike("'2028-01-01 00:00:00+00'", "'2027-01-01 00:00:02+00'"));
        assert!(alike("1798761600", "1798761602"));
        assert!(!alike("1798761600", "NULL"));
        assert!(alike("'aaaa-bb'", "'cccc-dd'"));
    }
}
