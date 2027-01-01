//! Texts that are found by what they mean. An agent uses it to look something up before it answers.
//!
//! It keeps the vectors in your database and compares all of a shelf in each search, which is fine up to some tens of thousands of texts.
//! For more, use an extension such as pgvector.

use std::collections::HashMap;

use super::{Embedder, Fault, Vector};
use crate::db::{self, Db, Migrations};
use crate::{Problem, sql};

/// How many vectors are read at once.
const PAGE: i64 = 1000;

/// The table of [`Library`].
pub fn migrations() -> Migrations {
    Migrations::new("stroma.library").step(
        "library",
        "CREATE TABLE stroma_library (shelf TEXT NOT NULL, id TEXT NOT NULL, model TEXT NOT NULL, text TEXT NOT NULL, vector {bytes} NOT NULL, PRIMARY KEY (shelf, id))",
    )
}

/// Why the library did not answer.
#[derive(Debug, Clone, thiserror::Error)]
pub enum LibraryError {
    /// The model did not measure the text.
    #[error(transparent)]
    Model(#[from] Fault),
    /// The database failed.
    #[error(transparent)]
    Base(#[from] db::Error),
}
impl From<LibraryError> for Problem {
    fn from(e: LibraryError) -> Self {
        match e {
            LibraryError::Model(f) => f.into(),
            LibraryError::Base(b) => b.into(),
        }
    }
}

/// A text that looks like what was asked.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The one that you gave to `put`.
    pub id: String,
    /// The text.
    pub text: String,
    /// From 0 to 1. What is close enough depends on the model: try it with your own texts.
    pub closeness: f32,
}

/// One shelf of texts. Each shelf is apart, so give one to each customer whose texts others must not see.
#[derive(Clone, Debug)]
pub struct Library {
    db: Db,
    shelf: String,
    model: Embedder,
}

impl Library {
    /// The shelf called `shelf`.
    pub fn new(db: &Db, shelf: &str, model: &Embedder) -> Self {
        Self { db: db.clone(), shelf: shelf.into(), model: model.clone() }
    }

    /// Keeps these `(id, text)`, and replaces the ones with the same `id`. Only what changed is measured, because measuring costs.
    /// Says how many were measured.
    pub async fn put<I: AsRef<str>, T: AsRef<str>>(&self, texts: &[(I, T)]) -> Result<usize, LibraryError> {
        let name = self.model.name();
        let mut new = vec![];
        for part in texts.chunks(500) {
            let ids: Vec<String> = part.iter().map(|(i, _)| i.as_ref().to_string()).collect();
            let known: Vec<(String, String)> =
                sql!("SELECT id, text FROM stroma_library WHERE shelf = {self.shelf} AND model = {name} AND id IN ({ids})").all(&self.db).await?;
            let known: HashMap<String, String> = known.into_iter().collect();
            new.extend(part.iter().filter(|(i, t)| known.get(i.as_ref()).is_none_or(|k| k != t.as_ref())));
        }
        // The model is asked before the transaction, so no connection waits for it...
        for part in new.chunks(100) {
            let said: Vec<&str> = part.iter().map(|(_, t)| t.as_ref()).collect();
            let vectors = self.model.documents(&said).await?;
            self.db
                .tx(|tx| {
                    let (shelf, name) = (&self.shelf, &name);
                    async move {
                        for ((i, t), v) in part.iter().zip(vectors) {
                            let (i, t, v) = (i.as_ref().to_string(), t.as_ref().to_string(), v.to_bytes());
                            sql!("INSERT INTO stroma_library (shelf, id, model, text, vector) VALUES ({shelf}, {i}, {name}, {t}, {v}) ON CONFLICT (shelf, id) DO UPDATE SET model = excluded.model, text = excluded.text, vector = excluded.vector").exec(&tx).await?;
                        }
                        Ok::<_, db::Error>(())
                    }
                })
                .await?;
        }
        Ok(new.len())
    }

    /// The `n` texts closest to `question`, the closest first. It does not see the texts that another model measured: `put` them again.
    pub async fn search(&self, question: &str, n: usize) -> Result<Vec<Found>, LibraryError> {
        let asked = self.model.query(question).await?;
        let name = self.model.name();
        let (mut best, mut after): (Vec<(f32, String)>, String) = (vec![], String::new());
        loop {
            let rows: Vec<(String, Vec<u8>)> =
                sql!("SELECT id, vector FROM stroma_library WHERE shelf = {self.shelf} AND model = {name} AND id > {after} ORDER BY id LIMIT {PAGE}")
                    .all(&self.db)
                    .await?;
            let last = rows.len() < PAGE as usize;
            if let Some((id, _)) = rows.last() {
                after.clone_from(id);
            }
            best.extend(rows.into_iter().filter_map(|(id, v)| Some((asked.closeness(&Vector::from_bytes(&v)?), id))));
            best.sort_by(|a, b| b.0.total_cmp(&a.0));
            best.truncate(n);
            if last {
                break;
            }
        }
        let ids: Vec<String> = best.iter().map(|(_, id)| id.clone()).collect();
        let texts: Vec<(String, String)> = sql!("SELECT id, text FROM stroma_library WHERE shelf = {self.shelf} AND id IN ({ids})").all(&self.db).await?;
        let mut texts: HashMap<String, String> = texts.into_iter().collect();
        Ok(best.into_iter().filter_map(|(closeness, id)| Some(Found { text: texts.remove(&id)?, id, closeness })).collect())
    }

    /// Takes away these texts, and says how many there were.
    pub async fn forget<I: AsRef<str>>(&self, ids: &[I]) -> Result<u64, LibraryError> {
        let ids: Vec<String> = ids.iter().map(|i| i.as_ref().to_string()).collect();
        Ok(sql!("DELETE FROM stroma_library WHERE shelf = {self.shelf} AND id IN ({ids})").exec(&self.db).await?)
    }
}
