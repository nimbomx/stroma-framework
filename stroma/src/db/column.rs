//! How a column of a row becomes a value of Rust, the same in every database.

use std::error::Error as _;

use jiff::Timestamp;
use jiff::civil::{Date, DateTime, Time};
use serde::de::DeserializeOwned;
use sqlx::sqlite::SqliteRow;
use sqlx::{Row as _, Sqlite, ValueRef};
use tokio_postgres::Row as PgRow;
use tokio_postgres::types::{FromSql, Kind, Type};
use uuid::Uuid;

use super::{Error, Json};

/// One row, as it came from the database.
#[derive(Clone, Copy)]
pub struct Columns<'r>(pub(super) Raw<'r>);

#[derive(Clone, Copy)]
pub(super) enum Raw<'r> {
    Pg(&'r PgRow),
    Lite(&'r SqliteRow),
}

/// Which column: by its name, or by its place from 0.
#[derive(Debug, Clone, Copy)]
pub enum At<'r> {
    /// Its name in the query.
    Name(&'r str),
    /// Its place, from 0.
    Place(usize),
}
impl<'r> From<&'r str> for At<'r> {
    fn from(n: &'r str) -> Self {
        Self::Name(n)
    }
}
impl From<usize> for At<'_> {
    fn from(n: usize) -> Self {
        Self::Place(n)
    }
}

impl<'r> Columns<'r> {
    /// Reads a column.
    pub fn get<T: Column>(&self, at: impl Into<At<'r>>) -> Result<T, Error> {
        T::read(&Cell { row: self.0, at: at.into() })
    }
}

/// One value of a row, before it is read.
pub struct Cell<'r> {
    row: Raw<'r>,
    at: At<'r>,
}

/// What a column can be read as. For a type of your own, read one of these and convert it:
///
/// ```
/// use stroma::db::{Cell, Column, Error};
/// enum Estado { Libre, Tomada }
/// impl Column for Estado {
///     fn read(c: &Cell<'_>) -> Result<Self, Error> {
///         match String::read(c)?.as_str() {
///             "libre" => Ok(Self::Libre),
///             "tomada" => Ok(Self::Tomada),
///             otro => Err(Error::Failed(format!("no conozco el estado {otro}"))),
///         }
///     }
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "una columna no se puede leer como `{Self}`",
    note = "si el valor es JSON, marca el campo con `#[row(json)]`; si es un tipo tuyo, dale `stroma::db::Column`",
    note = "si es una fecha o un UUID, usa los de `stroma::jiff` y `stroma::uuid`: con otra versión en tu Cargo.toml son otros tipos"
)]
pub trait Column: Sized {
    /// Reads the value.
    fn read(c: &Cell<'_>) -> Result<Self, Error>;
}

/// What can become an answer of a query: a struct with `#[derive(Row)]`, or a tuple with the columns in their order.
#[diagnostic::on_unimplemented(message = "una fila no se puede leer como `{Self}`", note = "ponle `#[derive(Row)]`")]
pub trait Record: Sized + Send {
    /// Reads the row.
    fn from_row(row: &Columns<'_>) -> Result<Self, Error>;
}

macro_rules! tuples {
    ($(($($t:ident $i:tt),+))*) => {$(
        impl<$($t: Column + Send),+> Record for ($($t,)+) {
            fn from_row(row: &Columns<'_>) -> Result<Self, Error> { Ok(($(row.get::<$t>($i)?,)+)) }
        }
    )*};
}
tuples! {
    (A 0) (A 0, B 1) (A 0, B 1, C 2) (A 0, B 1, C 2, D 3) (A 0, B 1, C 2, D 3, E 4) (A 0, B 1, C 2, D 3, E 4, F 5)
    (A 0, B 1, C 2, D 3, E 4, F 5, G 6) (A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7) (A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8)
}

fn pg_failed(e: tokio_postgres::Error) -> Error {
    // `tokio_postgres` says the column, and its cause says why...
    Error::Failed(e.source().map_or(e.to_string(), |why| format!("{e}: {why}")))
}
fn lite_failed(e: sqlx::Error) -> Error {
    Error::Failed(e.to_string())
}

/// `tokio_postgres` and `sqlx` each find a column in their own way.
macro_rules! at {
    ($cell:expr, |$i:ident| $body:expr) => {
        match $cell.at {
            At::Name($i) => $body,
            At::Place($i) => $body,
        }
    };
}

impl<'r> Cell<'r> {
    fn pg<T: FromSql<'r>>(&self, row: &'r PgRow) -> Result<T, Error> {
        at!(self, |i| row.try_get(i)).map_err(pg_failed)
    }
    fn lite<T: sqlx::Decode<'r, Sqlite> + sqlx::Type<Sqlite>>(&self, row: &'r SqliteRow) -> Result<T, Error> {
        at!(self, |i| row.try_get(i)).map_err(lite_failed)
    }
    fn is_null(&self) -> Result<bool, Error> {
        match self.row {
            Raw::Pg(r) => Ok(self.pg::<Option<Anything>>(r)?.is_none()),
            Raw::Lite(r) => Ok(at!(self, |i| r.try_get_raw(i)).map_err(lite_failed)?.is_null()),
        }
    }
    fn bad(&self, why: impl std::fmt::Display) -> Error {
        at!(self, |i| Error::Failed(format!("la columna {i} no se pudo leer: {why}")))
    }
    /// What SQLite keeps as text.
    fn written<T: std::str::FromStr<Err: std::fmt::Display>>(&self, row: &'r SqliteRow) -> Result<T, Error> {
        self.lite::<&str>(row)?.parse().map_err(|e| self.bad(e))
    }
}

/// Reads no value: only tells whether there is one.
struct Anything;
impl FromSql<'_> for Anything {
    fn from_sql(_: &Type, _: &[u8]) -> Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        Ok(Self)
    }
    fn accepts(_: &Type) -> bool {
        true
    }
}

/// A whole number of any width.
struct Whole(i64);
impl<'a> FromSql<'a> for Whole {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        Ok(Self(match *ty {
            Type::INT2 => i16::from_sql(ty, raw)?.into(),
            Type::INT4 => i32::from_sql(ty, raw)?.into(),
            _ => i64::from_sql(ty, raw)?,
        }))
    }
    fn accepts(ty: &Type) -> bool {
        matches!(*ty, Type::INT2 | Type::INT4 | Type::INT8)
    }
}

/// A number with decimals, of both widths.
struct Real(f64);
impl<'a> FromSql<'a> for Real {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        Ok(Self(if *ty == Type::FLOAT4 { f32::from_sql(ty, raw)?.into() } else { f64::from_sql(ty, raw)? }))
    }
    fn accepts(ty: &Type) -> bool {
        matches!(*ty, Type::FLOAT4 | Type::FLOAT8)
    }
}

/// A text, or a value of a type made with `CREATE TYPE ... AS ENUM`.
struct Text(String);
impl<'a> FromSql<'a> for Text {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        String::from_sql(ty, raw).map(Self)
    }
    fn accepts(ty: &Type) -> bool {
        <String as FromSql>::accepts(ty) || matches!(ty.kind(), Kind::Enum(_))
    }
}

impl<T: Column> Column for Option<T> {
    fn read(c: &Cell<'_>) -> Result<Self, Error> {
        if c.is_null()? { Ok(None) } else { T::read(c).map(Some) }
    }
}
impl<T: DeserializeOwned> Column for Json<T> {
    fn read(c: &Cell<'_>) -> Result<Self, Error> {
        match c.row {
            Raw::Pg(r) => c.pg(r),
            Raw::Lite(r) => c.lite(r),
        }
    }
}
impl Column for serde_json::Value {
    fn read(c: &Cell<'_>) -> Result<Self, Error> {
        Json::read(c).map(|j| j.0)
    }
}

macro_rules! whole {
    ($($t:ty)*) => {$(
        impl Column for $t {
            fn read(c: &Cell<'_>) -> Result<Self, Error> {
                let n = match c.row {
                    Raw::Pg(r) => c.pg::<Whole>(r)?.0,
                    Raw::Lite(r) => c.lite::<i64>(r)?,
                };
                n.try_into().map_err(|_| c.bad("el número no cabe"))
            }
        }
    )*};
}
whole!(i64 i32 i16 u64 u32 u16 u8);

/// `$pg` is what PostgreSQL gives, and `$lite` what SQLite does.
macro_rules! columns {
    ($($t:ty: |$c:ident, $p:ident| $pg:expr, |$l:ident| $lite:expr;)*) => {$(
        impl Column for $t {
            fn read($c: &Cell<'_>) -> Result<Self, Error> {
                match $c.row { Raw::Pg($p) => $pg, Raw::Lite($l) => $lite }
            }
        }
    )*};
}
columns! {
    bool: |c, r| c.pg(r), |r| c.lite(r);
    f64: |c, r| c.pg::<Real>(r).map(|x| x.0), |r| c.lite(r);
    String: |c, r| c.pg::<Text>(r).map(|x| x.0), |r| c.lite(r);
    Vec<u8>: |c, r| c.pg(r), |r| c.lite(r);
    Uuid: |c, r| c.pg(r), |r| c.written(r);
    Timestamp: |c, r| c.pg(r), |r| c.written(r);
    DateTime: |c, r| c.pg(r), |r| c.written(r);
    Date: |c, r| c.pg(r), |r| c.written(r);
    Time: |c, r| c.pg(r), |r| c.written(r);
}
