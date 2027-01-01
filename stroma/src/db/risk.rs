//! What a piece of SQL does to the tables that a database already has.
//!
//! It only speaks of what it found: a table that is not there, or has no rows, has nothing to lose.

use serde::Serialize;

use super::lab::{bare, split};
use super::{Db, Dialect, Error, Query};
use crate::sql;

/// A table with fewer rows than these is read in an instant, so nobody notices that it stops.
const MANY: i64 = 10_000;

/// What something can cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Harm {
    /// Data is deleted.
    Loses,
    /// Data that is already there changes.
    Changes,
    /// Others wait while it lasts.
    Stops,
    /// The program that is running now may fail.
    Breaks,
    /// It has code that cannot be read beforehand.
    Unknown,
}

/// Something to know before running a migration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Risk {
    /// Of what kind.
    pub harm: Harm,
    /// What happens, as a sentence.
    pub what: String,
    /// The migration that does it.
    pub migration: String,
    /// The statement, as it is written.
    pub statement: String,
}

/// What a statement does, before looking at any database.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Act {
    DropTable(String),
    DropColumn(String, String),
    Empty(String),
    Delete(String),
    Update(String, bool),
    /// It reads the whole table while nobody can write in it.
    Lock(String),
    Rename(String),
    Code,
}

/// The first name of `s`, without its schema.
fn name(s: &str) -> String {
    let s = s.trim();
    let mut s = s;
    for skip in ["if exists ", "if not exists ", "only ", "table "] {
        s = s.strip_prefix(skip).unwrap_or(s).trim_start();
    }
    let word = s.split([' ', '(', ';', ',']).next().unwrap_or("");
    word.rsplit('.').next().unwrap_or(word).trim_matches(['"', '`', '[', ']']).to_string()
}

fn acts(statement: &str) -> Vec<Act> {
    let s = bare(statement);
    let after = |w: &str| s.strip_prefix(w);
    if let Some(r) = after("drop table ") {
        let r = r.trim_start_matches("if exists ");
        return r.split(',').map(|t| Act::DropTable(name(t))).collect();
    }
    if let Some(r) = after("truncate ") {
        return r.split(',').map(|t| Act::Empty(name(t))).collect();
    }
    if let Some(r) = after("delete from ") {
        return vec![if s.contains(" where ") { Act::Delete(name(r)) } else { Act::Empty(name(r)) }];
    }
    if let Some(r) = after("update ") {
        return vec![Act::Update(name(r), s.contains(" where "))];
    }
    if s.starts_with("create index ") || s.starts_with("create unique index ") {
        let on = s.split_once(" on ").map(|(_, r)| name(r)).unwrap_or_default();
        return if s.contains(" concurrently ") { vec![] } else { vec![Act::Lock(on)] };
    }
    if s.starts_with("do ") || s.starts_with("call ") {
        return vec![Act::Code];
    }
    let Some(r) = after("alter table ") else { return vec![] };
    let table = name(r);
    let changes = r.split_once(&table).map_or("", |(_, c)| c.trim_start_matches('"'));
    let one = |c: &str| {
        let c = c.trim();
        if let Some(d) = c.strip_prefix("drop ") {
            let d = d.strip_prefix("column ").unwrap_or(d);
            let other = ["constraint ", "default", "not null", "identity", "expression"].iter().any(|w| d.starts_with(w));
            return (!other).then(|| Act::DropColumn(table.clone(), name(d)));
        }
        if c.starts_with("rename ") && !c.starts_with("rename constraint ") {
            return Some(Act::Rename(table.clone()));
        }
        let reads = c.contains(" type ") && c.starts_with("alter ")
            || c.ends_with("set not null")
            || c.starts_with("add ")
                && ["constraint ", "check", "foreign key", "primary key", "unique", "exclude"].iter().any(|w| c[4..].starts_with(w))
                && !c.contains("not valid")
            || c.starts_with("validate constraint ");
        reads.then(|| Act::Lock(table.clone()))
    };
    split(changes, ',').iter().filter_map(|c| one(c)).collect()
}

/// The tables that it stops while it reads them, which were not made by the same SQL.
pub(super) fn locks(texts: &[String]) -> Vec<String> {
    let (mut made, mut all): (Vec<String>, Vec<String>) = (vec![], vec![]);
    for s in texts.iter().flat_map(|t| split(t, ';')) {
        let b = bare(&s);
        if let Some(r) = b.strip_prefix("create table ") {
            made.push(name(r));
        }
        for a in acts(&s) {
            if let Act::Lock(t) | Act::DropColumn(t, _) | Act::Rename(t) | Act::Update(t, _) | Act::DropTable(t) | Act::Empty(t) | Act::Delete(t) = a
                && !made.contains(&t)
                && !all.contains(&t)
            {
                all.push(t);
            }
        }
    }
    all
}

/// How many statements there are.
pub(super) fn statements(text: &str) -> Vec<String> {
    split(text, ';').iter().filter(|s| !bare(s).is_empty()).map(|s| s.trim().to_string()).collect()
}

/// The real name of a table of `db`, or nothing if it has none.
async fn known(db: &Db, table: &str) -> Result<Option<String>, Error> {
    match db.dialect() {
        Dialect::Postgres => {
            sql!("SELECT c.relname::text FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = ANY (current_schemas(false)) AND c.relkind IN ('r', 'p') AND lower(c.relname) = lower({table}) LIMIT 1").scalar_opt(db).await
        }
        Dialect::Sqlite => sql!("SELECT name FROM sqlite_master WHERE type = 'table' AND lower(name) = lower({table})").scalar_opt(db).await,
    }
}

/// How many rows have something in `column`, or how many there are. It stops counting at `MANY`.
async fn rows(db: &Db, table: &str, column: Option<&str>) -> Result<i64, Error> {
    let quoted = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let filled = column.map_or(String::new(), |c| format!(" WHERE {} IS NOT NULL", quoted(c)));
    Query::raw(format!("SELECT count(*) FROM (SELECT 1 FROM {}{filled} LIMIT {MANY}) t", quoted(table))).scalar(db).await
}

fn many(n: i64) -> String {
    match n {
        1 => "1 fila".into(),
        n if n >= MANY => "10 000 filas o más".into(),
        n => format!("{n} filas"),
    }
}

/// What `text`, of the migration `label`, would do to what `db` has now.
pub(super) async fn risks(db: &Db, label: &str, text: &str) -> Result<Vec<Risk>, Error> {
    let mut all = vec![];
    for statement in statements(text) {
        for act in acts(&statement) {
            let found = match act {
                Act::Code => Some((Harm::Unknown, "Tiene un bloque de código, y no se puede saber de antemano qué cambia.".to_string())),
                Act::DropTable(t) | Act::DropColumn(t, _) | Act::Empty(t) | Act::Delete(t) | Act::Update(t, _) | Act::Lock(t) | Act::Rename(t)
                    if t.is_empty() =>
                {
                    None
                }
                Act::DropColumn(t, c) => match known(db, &t).await? {
                    // The column may be one that an earlier migration of the same run adds, and then it has nothing...
                    Some(t) => rows(db, &t, Some(&c))
                        .await
                        .ok()
                        .filter(|n| *n > 0)
                        .map(|n| (Harm::Loses, format!("Borra la columna {c} de {t}, que tiene datos en {}.", many(n)))),
                    None => None,
                },
                Act::Rename(t) => known(db, &t)
                    .await?
                    .map(|t| (Harm::Breaks, format!("Cambia un nombre en {t}. Un programa anterior que siga corriendo ya no lo encuentra."))),
                Act::DropTable(ref t) | Act::Empty(ref t) | Act::Delete(ref t) | Act::Update(ref t, _) | Act::Lock(ref t) => match known(db, t).await? {
                    None => None,
                    Some(t) => {
                        let n = rows(db, &t, None).await?;
                        let many = many(n);
                        match act {
                            _ if n == 0 => None,
                            Act::DropTable(_) => Some((Harm::Loses, format!("Borra la tabla {t}, con {many}."))),
                            Act::Empty(_) => Some((Harm::Loses, format!("Borra todo lo que hay en {t}: {many}."))),
                            Act::Delete(_) => Some((Harm::Loses, format!("Borra de {t} las filas que cumplen su condición. Hoy tiene {many}."))),
                            Act::Update(_, false) => Some((Harm::Changes, format!("Cambia todas las filas de {t}: {many}."))),
                            Act::Update(..) => Some((Harm::Changes, format!("Cambia en {t} las filas que cumplen su condición. Hoy tiene {many}."))),
                            _ if n < MANY => None,
                            _ => Some((Harm::Stops, format!("Nadie puede escribir en {t} mientras la recorre. Tiene {many}."))),
                        }
                    }
                },
            };
            all.extend(found.map(|(harm, what)| Risk { harm, what, migration: label.into(), statement: statement.clone() }));
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entiende_cada_sentencia() {
        let t = |s: &str| s.to_string();
        for (s, a) in [
            ("DROP TABLE IF EXISTS a, public.\"b\" CASCADE", vec![Act::DropTable(t("a")), Act::DropTable(t("b"))]),
            ("-- DROP TABLE a\nALTER TABLE ONLY a DROP COLUMN x, ADD y INT, DROP CONSTRAINT z, ALTER w DROP NOT NULL", vec![Act::DropColumn(t("a"), t("x"))]),
            ("ALTER TABLE a ALTER COLUMN x TYPE BIGINT, ADD CONSTRAINT c CHECK (x > 0) NOT VALID", vec![Act::Lock(t("a"))]),
            ("ALTER TABLE a ADD COLUMN tipo TEXT NOT NULL DEFAULT 'DROP TABLE b'", vec![]),
            ("ALTER TABLE a RENAME TO b", vec![Act::Rename(t("a"))]),
            ("TRUNCATE TABLE a", vec![Act::Empty(t("a"))]),
            ("DELETE FROM a", vec![Act::Empty(t("a"))]),
            ("DELETE FROM a WHERE b", vec![Act::Delete(t("a"))]),
            ("UPDATE a SET b = 1", vec![Act::Update(t("a"), false)]),
            ("CREATE UNIQUE INDEX i ON a (b)", vec![Act::Lock(t("a"))]),
            ("CREATE INDEX CONCURRENTLY i ON a (b)", vec![]),
            ("CREATE TABLE a (b INT)", vec![]),
            ("INSERT INTO a VALUES ('; DELETE FROM a')", vec![]),
            ("DO $$ BEGIN DELETE FROM a; END $$", vec![Act::Code]),
        ] {
            assert_eq!(acts(s), a, "{s}");
        }
        assert_eq!(locks(&[t("CREATE TABLE a (x INT); CREATE INDEX i ON a (x)"), t("ALTER TABLE b DROP c; UPDATE b SET d = 1")]), ["b"]);
    }
}
