use super::{Db, Dialect, Error};
use crate::sql;

/// What will make the database slow when it grows, as sentences for whoever writes the migrations. Empty when nothing is wrong.
///
/// It finds each table with row level security whose rule filters by columns that no index starts with: with few rows nobody
/// notices, and later every query reads the whole table. With SQLite there is nothing to look at. `db migrate` shows it too.
pub async fn review(db: &Db) -> Result<Vec<String>, Error> {
    if db.dialect() == Dialect::Sqlite {
        return Ok(vec![]);
    }
    // PostgreSQL writes down which columns each rule reads. Those of an INSERT look at one row, so they need no index...
    let found: Vec<(String, String)> = sql!(
        "SELECT DISTINCT c.relname::text, string_agg(DISTINCT a.attname::text, ', ')
         FROM pg_policy p
         JOIN pg_class c ON c.oid = p.polrelid AND c.relrowsecurity
         JOIN pg_namespace n ON n.oid = c.relnamespace AND n.nspname = ANY (current_schemas(false))
         JOIN pg_depend d ON d.classid = 'pg_policy'::regclass AND d.objid = p.oid
              AND d.refclassid = 'pg_class'::regclass AND d.refobjid = c.oid AND d.refobjsubid > 0
         JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = d.refobjsubid
         WHERE p.polcmd <> 'a'
         GROUP BY p.oid, c.oid, c.relname
         HAVING NOT bool_or(EXISTS (
             SELECT 1 FROM pg_index i WHERE i.indrelid = c.oid AND i.indisvalid AND i.indpred IS NULL AND i.indkey[0] = a.attnum))
         ORDER BY 1"
    )
    .all(db)
    .await?;
    Ok(found
        .into_iter()
        .map(|(table, columns)| {
            let first = columns.split(", ").next().unwrap_or_default();
            format!("La tabla `{table}` tiene una regla por fila sobre {columns} y ningún índice empieza ahí: cada consulta la lee completa. Agrega `CREATE INDEX ON {table} ({first})`, o un índice que empiece con esa columna.")
        })
        .collect())
}
