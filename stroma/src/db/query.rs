use std::borrow::Cow;
use std::sync::atomic::Ordering;

use jiff::Timestamp;
use jiff::civil::{Date, DateTime, Time};
use sqlx::sqlite::SqliteArguments;
use sqlx::{Arguments, AssertSqlSafe, Sqlite};
use tokio_postgres::Row as PgRow;
use uuid::Uuid;

use super::column::{Columns, Raw, Record};
use super::pg::Done;
use super::watch;
use super::{Db, Dialect, Error, Link};

/// A value on its way to the database.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Value {
    /// Nothing, in a column of this kind.
    Null(Kind),
    /// A whole number.
    Int(i64),
    /// A short whole number, for what asks for exactly an `integer`.
    Int4(i32),
    /// A `smallint`. PostgreSQL widens it alone wherever a longer one goes.
    Int2(i16),
    /// A number with decimals.
    Real(f64),
    /// A text.
    Text(String),
    /// Yes or no.
    Bool(bool),
    /// Raw bytes.
    Bytes(Vec<u8>),
    /// A JSON document.
    Json(serde_json::Value),
    /// An identifier.
    Uuid(Uuid),
    /// A moment, the same in every time zone.
    Timestamp(Timestamp),
    /// A date and an hour, without saying where.
    DateTime(DateTime),
    /// A date.
    Date(Date),
    /// An hour of the day.
    Time(Time),
    /// Several values for `IN ({ids})`.
    List(Vec<Value>),
}

/// The type of a missing value, which PostgreSQL needs to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
#[non_exhaustive]
pub enum Kind {
    Int,
    Int4,
    Int2,
    Real,
    Text,
    Bool,
    Bytes,
    Json,
    Uuid,
    Timestamp,
    DateTime,
    Date,
    Time,
}

/// What can go between the braces of `sql!`.
#[diagnostic::on_unimplemented(message = "`{Self}` no puede ser un valor de `sql!`", note = "conviértelo antes, o dale `stroma::db::ToValue`")]
pub trait ToValue {
    /// Its kind of column.
    const KIND: Kind;
    /// A copy for the query.
    fn to_value(&self) -> Value;
}

macro_rules! to_value {
    ($($t:ty => $kind:ident, |$x:ident| $e:expr;)*) => {$(
        impl ToValue for $t {
            const KIND: Kind = Kind::$kind;
            fn to_value(&self) -> Value { let $x = self; Value::$kind($e) }
        }
    )*};
}
to_value! {
    i64 => Int, |x| *x;
    i32 => Int4, |x| *x;
    i16 => Int2, |x| *x;
    u32 => Int, |x| (*x).into();
    u16 => Int4, |x| (*x).into();
    u8 => Int4, |x| (*x).into();
    f64 => Real, |x| *x;
    bool => Bool, |x| *x;
    str => Text, |x| x.into();
    String => Text, |x| x.clone();
    Cow<'_, str> => Text, |x| x.to_string();
    [u8] => Bytes, |x| x.into();
    Vec<u8> => Bytes, |x| x.clone();
    bytes::Bytes => Bytes, |x| x.to_vec();
    serde_json::Value => Json, |x| x.clone();
    Uuid => Uuid, |x| *x;
    Timestamp => Timestamp, |x| *x;
    DateTime => DateTime, |x| *x;
    Date => Date, |x| *x;
    Time => Time, |x| *x;
}

impl<T: ToValue + ?Sized> ToValue for &T {
    const KIND: Kind = T::KIND;
    fn to_value(&self) -> Value {
        (**self).to_value()
    }
}
impl<T: ToValue> ToValue for Option<T> {
    const KIND: Kind = T::KIND;
    fn to_value(&self) -> Value {
        self.as_ref().map_or(Value::Null(T::KIND), ToValue::to_value)
    }
}
impl<T: serde::Serialize> ToValue for super::Json<T> {
    const KIND: Kind = Kind::Json;
    fn to_value(&self) -> Value {
        Value::Json(serde_json::to_value(&self.0).unwrap_or_default())
    }
}
macro_rules! lists {
    ($($t:ty),*) => {$(
        impl ToValue for [$t] {
            const KIND: Kind = <$t as ToValue>::KIND;
            fn to_value(&self) -> Value { Value::List(self.iter().map(ToValue::to_value).collect()) }
        }
        impl ToValue for Vec<$t> {
            const KIND: Kind = <$t as ToValue>::KIND;
            fn to_value(&self) -> Value { self.as_slice().to_value() }
        }
    )*};
}
lists!(i64, i32, String, &str, Uuid, Date);

/// A query with its values. `sql!` makes them, and nothing runs until one of its verbs does.
#[derive(Debug, Clone)]
#[must_use = "una consulta no corre hasta que llamas `exec`, `all`, `one`, `opt` o `scalar`"]
pub struct Query {
    text: Cow<'static, str>,
    values: Vec<Value>,
}

impl Query {
    #[doc(hidden)]
    pub fn new_static(text: &'static str, values: Vec<Value>) -> Self {
        Self { text: Cow::Borrowed(text), values }
    }

    pub(crate) fn raw(text: String) -> Self {
        Self { text: Cow::Owned(text), values: vec![] }
    }

    /// Puts another piece after this one: `sql!("SELECT ... WHERE a = {a}").and(sql!("ORDER BY id"))`.
    pub fn and(mut self, more: Query) -> Self {
        let shift = self.values.len();
        let text = self.text.to_mut();
        text.push(' ');
        renumber(&more.text, |n, out| out.push_str(&format!("${}", n + shift)), text);
        self.values.extend(more.values);
        self
    }

    /// Like `and`, only when `yes`.
    pub fn and_if(self, yes: bool, more: impl FnOnce() -> Query) -> Self {
        if yes { self.and(more()) } else { self }
    }

    /// The text that travels, with its places numbered.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Opens each list into as many places as it has values.
    fn ready(self) -> (Cow<'static, str>, Vec<Value>) {
        if !self.values.iter().any(|v| matches!(v, Value::List(_))) {
            return (self.text, self.values);
        }
        let mut flat = Vec::new();
        let places: Vec<String> = self
            .values
            .into_iter()
            .map(|v| match v {
                Value::List(vs) if vs.is_empty() => "NULL".into(),
                Value::List(vs) => {
                    let from = flat.len() + 1;
                    flat.extend(vs);
                    (from..=flat.len()).map(|i| format!("${i}")).collect::<Vec<_>>().join(", ")
                }
                v => {
                    flat.push(v);
                    format!("${}", flat.len())
                }
            })
            .collect();
        let mut text = String::new();
        renumber(&self.text, |n, out| out.push_str(&places[n - 1]), &mut text);
        (Cow::Owned(text), flat)
    }

    /// Runs it, and says how many rows it changed.
    pub async fn exec(self, db: &Db) -> Result<u64, Error> {
        let (text, values) = self.ready();
        let _seen = watch::timer(&text);
        match db.link.is_pg() {
            true => Ok(pg(db, &text, &values).await?.1),
            false => lite!(db, text, values, |q, on| q.execute(on).await.map(|r| r.rows_affected()).map_err(Error::from)),
        }
    }

    /// Runs it when its answer matters to nobody. Inside a transaction of PostgreSQL it travels with the next statement or with the end,
    /// and its failure comes out there.
    pub(crate) async fn later(self, db: &Db) -> Result<(), Error> {
        let slot = match &db.link {
            // After a savepoint each failure has to come out in its own part, so that only that part is undone...
            Link::PgTx(slot, savepoints) if savepoints.load(Ordering::Relaxed) == 0 => slot,
            _ => return self.exec(db).await.map(drop),
        };
        let (text, values) = self.ready();
        let _seen = watch::timer(&text);
        let mut held = slot.lock().await;
        held.as_mut().ok_or_else(ended)?.later(&text, values).await.map_err(|e| report(e.into(), &text))
    }

    /// Every row.
    pub async fn all<T: Record>(self, db: &Db) -> Result<Vec<T>, Error> {
        let (text, values) = self.ready();
        let _seen = watch::timer(&text);
        match db.link.is_pg() {
            true => read(&pg(db, &text, &values).await?.0, &text),
            false => lite!(db, text, values, |q, on| match q.fetch_all(on).await {
                Ok(rows) => rows.iter().map(lite_row).collect(),
                Err(e) => Err(Error::from(e)),
            }),
        }
    }

    /// The first row, if there is one.
    pub async fn opt<T: Record>(self, db: &Db) -> Result<Option<T>, Error> {
        let (text, values) = self.ready();
        let _seen = watch::timer(&text);
        match db.link.is_pg() {
            true => {
                let (mut rows, _) = pg(db, &text, &values).await?;
                rows.truncate(1);
                Ok(read(&rows, &text)?.pop())
            }
            false => lite!(db, text, values, |q, on| match q.fetch_optional(on).await {
                Ok(row) => row.as_ref().map(lite_row).transpose(),
                Err(e) => Err(Error::from(e)),
            }),
        }
    }

    /// The first row, or `Error::NotFound`.
    pub async fn one<T: Record>(self, db: &Db) -> Result<T, Error> {
        self.opt(db).await?.ok_or(Error::NotFound)
    }

    /// The first column of the first row, or `Error::NotFound`.
    pub async fn scalar<T>(self, db: &Db) -> Result<T, Error>
    where
        (T,): Record,
    {
        Ok(self.one::<(T,)>(db).await?.0)
    }

    /// The first column of the first row, if there is one.
    pub async fn scalar_opt<T>(self, db: &Db) -> Result<Option<T>, Error>
    where
        (T,): Record,
    {
        Ok(self.opt::<(T,)>(db).await?.map(|x| x.0))
    }

    /// The first column of every row.
    pub async fn scalars<T>(self, db: &Db) -> Result<Vec<T>, Error>
    where
        (T,): Record,
    {
        Ok(self.all::<(T,)>(db).await?.into_iter().map(|x| x.0).collect())
    }
}

/// Copies `text` to `out`, and lets `place` write each `$n`.
fn renumber(text: &str, mut place: impl FnMut(usize, &mut String), out: &mut String) {
    let mut rest = text;
    while let Some(i) = rest.find('$') {
        let digits = rest[i + 1..].bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            out.push_str(&rest[..=i]);
            rest = &rest[i + 1..];
            continue;
        }
        out.push_str(&rest[..i]);
        place(rest[i + 1..i + 1 + digits].parse().unwrap_or(1), out);
        rest = &rest[i + 1 + digits..];
    }
    out.push_str(rest);
}

/// Runs the statement on the connection to PostgreSQL that this `Db` has.
async fn pg(db: &Db, text: &str, values: &[Value]) -> Result<Done, Error> {
    let done = match &db.link {
        Link::Pg(p) => p.run(text, values).await,
        Link::PgTx(slot, _) => {
            let mut held = slot.lock().await;
            let held = held.as_mut().ok_or_else(ended)?;
            held.inside(async |c| c.run(text, values, false).await).await.map_err(Error::from)
        }
        _ => unreachable!("lo revisa `is_pg`"),
    };
    done.map_err(|e| report(e, text))
}

fn read<T: Record>(rows: &[PgRow], text: &str) -> Result<Vec<T>, Error> {
    rows.iter().map(|r| T::from_row(&Columns(Raw::Pg(r)))).collect::<Result<_, _>>().map_err(|e| report(e, text))
}
fn lite_row<T: Record>(r: &sqlx::sqlite::SqliteRow) -> Result<T, Error> {
    T::from_row(&Columns(Raw::Lite(r)))
}

/// Runs the same code with the connection to SQLite that this `Db` has.
macro_rules! lite {
    ($db:expr, $text:expr, $values:expr, |$q:ident, $on:ident| $body:expr) => {{
        let shown = $text.clone();
        let sql = match $text {
            Cow::Borrowed(s) => sqlx::SqlStr::from_static(s),
            Cow::Owned(s) => sqlx::SqlSafeStr::into_sql_str(AssertSqlSafe(s)),
        };
        let $q = sqlx::query_with::<Sqlite, _>(sql, lite_args($values)?);
        let out = match &$db.link {
            Link::Lite($on) => $body,
            Link::LiteTx(slot, _) => {
                let mut held = slot.lock().await;
                let $on = &mut **held.as_mut().ok_or_else(ended)?;
                $body
            }
            _ => unreachable!("lo revisa `is_pg`"),
        };
        out.map_err(|e| report(e, &shown))
    }};
}
use lite;

fn ended() -> Error {
    Error::Failed("la transacción ya terminó".into())
}

/// Writes in the log which query failed, without its values, which may be private.
pub(super) fn report(e: Error, text: &str) -> Error {
    if let Error::Failed(why) = &e {
        let short: Vec<&str> = text.split_whitespace().take(14).collect();
        let said = format!("base: {why} en: {}", short.join(" "));
        tracing::error!("{said}");
        crate::command::note(said);
    }
    e
}

fn lite_args(values: Vec<Value>) -> Result<SqliteArguments, Error> {
    let mut a = SqliteArguments::default();
    for v in values {
        match v {
            Value::Null(Kind::Int | Kind::Int4 | Kind::Int2) => a.add(None::<i64>),
            Value::Null(Kind::Real) => a.add(None::<f64>),
            Value::Null(Kind::Text | Kind::Uuid | Kind::Timestamp | Kind::DateTime | Kind::Date | Kind::Time) => a.add(None::<String>),
            Value::Null(Kind::Bool) => a.add(None::<bool>),
            Value::Null(Kind::Bytes) => a.add(None::<Vec<u8>>),
            Value::Null(Kind::Json) => a.add(None::<sqlx::types::Json<serde_json::Value>>),
            Value::Int(x) => a.add(x),
            Value::Int4(x) => a.add(x),
            Value::Int2(x) => a.add(x),
            Value::Real(x) => a.add(x),
            Value::Text(x) => a.add(x),
            Value::Bool(x) => a.add(x),
            Value::Bytes(x) => a.add(x),
            Value::Json(x) => a.add(sqlx::types::Json(x)),
            Value::Uuid(x) => a.add(x.to_string()),
            // Always as long, so that comparing the texts compares the moments, and with the microseconds that PostgreSQL keeps...
            Value::Timestamp(x) => a.add(x.strftime("%Y-%m-%dT%H:%M:%S.%6fZ").to_string()),
            Value::DateTime(x) => a.add(x.strftime("%Y-%m-%dT%H:%M:%S.%6f").to_string()),
            Value::Date(x) => a.add(x.to_string()),
            Value::Time(x) => a.add(x.strftime("%H:%M:%S.%6f").to_string()),
            Value::List(_) => Ok(()),
        }
        .map_err(|e| Error::Failed(e.to_string()))?;
    }
    Ok(a)
}

/// Several statements at once.
pub(super) async fn script(db: &Db, sql: String) -> Result<(), Error> {
    match &db.link {
        Link::Pg(p) => {
            let held = p.take().await?;
            let done = held.client.batch_execute(&sql).await;
            Ok(held.after(done)?)
        }
        Link::PgTx(s, _) => {
            let mut held = s.lock().await;
            Ok(held.as_mut().ok_or_else(ended)?.inside(async |c| c.client.batch_execute(&sql).await).await?)
        }
        Link::Lite(p) => Ok(sqlx::raw_sql(AssertSqlSafe(sql)).execute(p).await.map(drop)?),
        Link::LiteTx(s, _) => Ok(sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut **s.lock().await.as_mut().ok_or_else(ended)?).await.map(drop)?),
    }
}

/// `sql` with the words for the types that differ between databases.
pub(super) fn words(sql: &str, d: Dialect) -> String {
    let pairs = match d {
        Dialect::Postgres => [
            ("{id}", "BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY"),
            ("{int}", "BIGINT"),
            ("{bool}", "BOOLEAN"),
            ("{bytes}", "BYTEA"),
            ("{real}", "DOUBLE PRECISION"),
            ("{json}", "JSONB"),
            ("{uuid}", "UUID"),
            ("{timestamp}", "TIMESTAMPTZ"),
            ("{date}", "DATE"),
            ("{time}", "TIME"),
        ],
        Dialect::Sqlite => [
            ("{id}", "INTEGER PRIMARY KEY"),
            ("{int}", "INTEGER"),
            ("{bool}", "BOOLEAN"),
            ("{bytes}", "BLOB"),
            ("{real}", "REAL"),
            ("{json}", "TEXT"),
            ("{uuid}", "TEXT"),
            ("{timestamp}", "TEXT"),
            ("{date}", "TEXT"),
            ("{time}", "TEXT"),
        ],
    };
    pairs.iter().fold(sql.to_string(), |s, (w, t)| s.replace(w, t))
}
